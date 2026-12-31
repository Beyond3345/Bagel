//! The copy kept before an update changes the data, and data that is damaged.

use super::*;

/// The copies kept before an update, in `folder`.
fn kept(folder: &Path) -> Vec<PathBuf> {
    let all = recent(&[folder.to_owned()], None)
        .into_iter()
        .map(|r| r.path);
    all.filter(|p| p.to_string_lossy().contains("before-update"))
        .collect()
}

#[test]
fn data_from_an_older_bagel_is_copied_before_it_is_updated() {
    let dir = temp_dir("before-update");
    let db_path = dir.join(db::FILE);
    let rows = "INSERT INTO terms (id, year, name) VALUES (1, 'Year 1', 'Old');";
    db::make_old(&db_path, None, 10, rows);
    let own = default_folder(&dir);

    // no copy, no update
    fs::write(&own, b"in the way").unwrap();
    let e = lock::open_data(&dir, None).unwrap_err().to_string();
    assert!(e.contains("couldn't keep a copy"), "{e}");
    let version = |p: &Path| {
        let c = Connection::open(p).unwrap();
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(version(&db_path), 10);
    fs::remove_file(&own).unwrap();

    // the chosen folder is away: beside the data then
    let conn = Connection::open(&db_path).unwrap();
    let cloud = dir.join("cloud");
    settings::set(&conn, settings::BACKUP_FOLDER, cloud.to_str()).unwrap();
    drop(conn);
    drop(lock::open_data(&dir, None).unwrap());
    let copies = kept(&own);
    assert_eq!(copies.len(), 1);
    assert!(version(&copies[0]) == 10 && version(&db_path) > 10);
    drop(lock::open_data(&dir, None).unwrap());
    assert_eq!(kept(&own).len(), 1, "only before an update");

    restore(&copies[0], &db_path, None).unwrap();
    assert_eq!(terms(&db_path, None), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_copy_of_encrypted_data_is_locked_too() {
    let dir = temp_dir("before-update-locked");
    let db_path = dir.join(db::FILE);
    lock::turn_on_lock(&dir, "password").unwrap();
    let key = lock::unlock(&dir, "password").unwrap();
    let cloud = dir.join("cloud");
    fs::create_dir_all(&cloud).unwrap();
    db::make_old(&db_path, Some(&key), 11, "");
    let conn = Connection::open(&db_path).unwrap();
    db::unlock(&conn, Some(&key)).unwrap();
    settings::set(&conn, settings::BACKUP_FOLDER, cloud.to_str()).unwrap();
    drop(conn);
    drop(lock::open_data(&dir, Some(&key)).unwrap());
    let copies = kept(&cloud);
    assert_eq!(copies.len(), 1);
    assert!(db::is_encrypted(&copies[0]).unwrap() && lock_beside(&copies[0]).exists());
    assert!(lock::unlock_backup(&copies[0], &dir, "password").is_ok());
    fs::remove_dir_all(&dir).unwrap();
}

/// Data whose last pages are overwritten, and which still opens.
fn damaged(name: &str, encrypted: bool) -> (PathBuf, PathBuf, Option<Key>) {
    let (dir, db_path) = data(name);
    let conn = db::open(&db_path, None).unwrap();
    for i in 0..3000 {
        let sql = "INSERT INTO people (name, email) VALUES (?1, ?2)";
        conn.execute(sql, (format!("P{i}"), "x".repeat(200)))
            .unwrap();
    }
    drop(conn);
    let key = encrypted.then(|| encrypt(&dir, "password"));
    let mut bytes = fs::read(&db_path).unwrap();
    let n = bytes.len();
    bytes[n - 40_000..n - 30_000].fill(0x5a);
    fs::write(&db_path, bytes).unwrap();
    (dir, db_path, key)
}

#[test]
fn damaged_data_is_not_backed_up_over_good_backups() {
    let (dir, db_path, _) = damaged("damaged-auto", false);
    let conn = lock::open_data(&dir, None).unwrap();
    let job = auto::start(&conn, &db_path, None).unwrap().unwrap();
    let e = job.run().unwrap_err().to_string();
    assert!(e.contains("damaged"), "{e}");
    assert!(!default_folder(&dir).exists());
    drop(conn);
    fs::remove_dir_all(&dir).unwrap();
}

/// The same for "Back up now", which otherwise says it worked and silences the warning.
#[test]
fn damaged_data_is_not_backed_up_by_hand_either() {
    for encrypted in [false, true] {
        let (dir, db_path, key) = damaged("damaged-hand", encrypted);
        let conn = lock::open_data(&dir, key.as_ref()).unwrap();
        let folder = made_folder(&dir, "b");
        let e = backup(&conn, &db_path, &folder, key.as_ref()).unwrap_err();
        assert!(e.to_string().contains("damaged"), "{e}");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(settings::get(&conn, settings::LAST_BACKUP).unwrap(), None);
        drop(conn);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_failed_conversion_leaves_no_copy() {
    let (dir, db_path, key) = damaged("damaged-convert", true);
    lock::decrypt_db(&db_path, &key.unwrap()).unwrap_err();
    assert!(!db::sibling(&db_path, "converting").exists());
    fs::remove_dir_all(&dir).unwrap();
}
