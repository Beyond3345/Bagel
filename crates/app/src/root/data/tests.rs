use super::make::*;
use super::*;
use bagel_core::backup::Restored;
use bagel_core::settings;

#[test]
fn a_restore_says_what_was_kept_and_what_happened_to_sync() {
    let done = Restored {
        kept: Some("/data/bagel-before-restore-2026-12-26-1405.db".into()),
        lock: LockAfter::FromBackup,
        sync_was_on: false,
    };
    let text = |sync| {
        told_restored(&done, sync, Vec::new(), false)
            .lines()
            .join(" ")
    };
    assert!(text(true).contains("bagel-before-restore-2026-12-26-1405.db"));
    assert!(text(true).contains("Sync is off"));
    assert!(text(true).contains(SYNC_JOIN) && text(true).contains(SYNC_KEEP));
    assert!(!text(false).contains("Sync"));
    assert!(text(false).contains("password"));
    // the data may have been plain before
    assert!(!lock_words(LockAfter::KeptEncrypted).contains("stays encrypted"));
}

#[test]
fn a_restore_keeps_how_this_computer_backs_up() {
    let dir = std::env::temp_dir().join(format!("bagel-own-tag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let conn = lock::open_data(&dir, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("aaaa")).unwrap();
    // the first backup is copied before its folder is noted
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b"), None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, Some("daily")).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("bbbb")).unwrap();
    let own = own_settings(&conn);
    assert_eq!(own.len(), 7);
    drop(conn);
    for (own, folder, tag) in [(&own[..], true, Some("bbbb")), (&[], false, None)] {
        let (file, key) = (file.clone(), None);
        make(&dir, Change::Restore { file, key }, None, own, None).unwrap();
        let conn = lock::open_data(&dir, None).unwrap();
        let get = |k| settings::get(&conn, k).unwrap();
        assert_eq!(get(settings::BACKUP_FOLDER).is_some(), folder);
        assert_eq!(get(settings::AUTO_BACKUP).is_some(), folder);
        assert_eq!(get(settings::AUTO_BACKUP_TAG).as_deref(), tag);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_backup_with_automatic_backups_off_does_not_turn_them_off() {
    let dir = std::env::temp_dir().join(format!("bagel-own-unset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let conn = lock::open_data(&dir, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, Some("off")).unwrap();
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b"), None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, None).unwrap();
    let own = own_settings(&conn);
    drop(conn);
    make(&dir, Change::Restore { file, key: None }, None, &own, None).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let conn = lock::open_data(&dir, None).unwrap();
    assert_eq!(settings::get(&conn, settings::AUTO_BACKUP).unwrap(), None);
    drop(conn);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_restore_takes_this_computer_out_of_the_sync_folder() {
    let dir = std::env::temp_dir().join(format!("bagel-sync-entry-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("shared")).unwrap();
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let conn = lock::open_data(&dir, None).unwrap();
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b"), None).unwrap();
    sync::turn_on(&conn, &dir.join("shared"), "A").unwrap();
    let entry = sync_entry(&conn).unwrap();
    let (root, sync_key, id) = entry.clone();
    assert!(sync::vault::device(&root, &sync_key, &id).is_some());
    drop(conn);
    make(
        &dir,
        Change::Restore { file, key: None },
        Some(entry),
        &[],
        None,
    )
    .unwrap();
    assert!(sync::vault::device(&root, &sync_key, &id).is_none());
    assert!(!sync::is_on(&lock::open_data(&dir, None).unwrap()).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two University folders, both with the backup's file at the same place in them.
#[test]
fn a_restore_keeps_this_computers_university_folder() {
    let dir = std::env::temp_dir().join(format!("bagel-own-base-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["b", "old/Y1T1/AA100", "new"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(dir.join("old/Y1T1/AA100/w1.pdf"), b"x").unwrap();
    let conn = lock::open_data(&dir, None).unwrap();
    let set = |c: &Connection, k, v: &Path| settings::set(c, k, v.to_str()).unwrap();
    set(&conn, settings::BASE_FOLDER, &dir.join("old"));
    settings::set(&conn, settings::ORGANISE, Some("1")).unwrap();
    conn.execute_batch(
        "INSERT INTO terms (id, year, name, folder) VALUES (1, 'Year 1', 'T1', 'Y1T1');
         INSERT INTO courses (id, term_id, code, name, credits, folder) VALUES (2, 1, 'AA100', 'A', 3, 'AA100');
         INSERT INTO links (id, course_id, kind, path) VALUES (3, 2, 'file', 'Y1T1/AA100/w1.pdf');",
    )
    .unwrap();
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b"), None).unwrap();
    drop(conn);
    let restored = |own: &[(&'static str, Option<String>)]| {
        let (file, key) = (file.clone(), None);
        let (_, told) = make(&dir, Change::Restore { file, key }, None, own, None).unwrap();
        let conn = lock::open_data(&dir, None).unwrap();
        let links = bagel_core::links::links(&conn, bagel_core::links::Owner::Course(2)).unwrap();
        let base = settings::get(&conn, settings::BASE_FOLDER)
            .unwrap()
            .unwrap();
        (links[0].missing, base, told.lines().join(" "))
    };
    let own = |base: &str, on: Option<&str>| {
        let base = dir.join(base).to_str().map(str::to_owned);
        vec![
            (settings::BASE_FOLDER, base),
            (settings::ORGANISE, on.map(str::to_owned)),
        ]
    };
    // another folder was chosen since, and the old one is still there: the file opens from it
    let (missing, base, said) = restored(&own("new", Some("1")));
    assert!(!missing && base.ends_with("new"));
    assert!(
        said.contains("AA100"),
        "its folder isn't in the new one: {said}"
    );
    // none was chosen here: the backup's stays
    assert!(
        restored(&[(settings::BASE_FOLDER, None), (settings::ORGANISE, None)])
            .1
            .ends_with("old")
    );
    // the folder was moved
    std::fs::remove_dir(dir.join("new")).unwrap();
    std::fs::rename(dir.join("old"), dir.join("new")).unwrap();
    let (missing, base, said) = restored(&own("new", Some("1")));
    assert!(!missing && base.ends_with("new") && !said.contains("AA100"));
    let (_, _, said) = restored(&own("gone", None));
    assert!(said.contains("isn't there"), "{said}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unencrypted_backup_does_not_leave_the_data_unencrypted() {
    let dir = std::env::temp_dir().join(format!("bagel-sealed-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("b")).unwrap();
    let db_path = dir.join(db::FILE);
    let conn = lock::open_data(&dir, None).unwrap();
    let file = backup::backup(&conn, &db_path, &dir.join("b"), None).unwrap();
    drop(conn);
    lock::turn_on_lock(&dir, "a long password").unwrap();
    let key = lock::unlock(&dir, "a long password").unwrap();
    // with the key at hand it is encrypted again; without it the words say that it isn't
    for (current, again) in [(Some(&key), true), (None, false)] {
        if !db::is_encrypted(&db_path).unwrap() {
            lock::encrypt_db(&db_path, &key).unwrap();
        }
        let (file, key) = (file.clone(), None);
        let (_, told) = make(&dir, Change::Restore { file, key }, None, &[], current).unwrap();
        assert_eq!(db::is_encrypted(&db_path).unwrap(), again);
        assert_eq!(
            told.lines().join(" ").contains("encrypted your data again"),
            again
        );
        lock::open_data(&dir, current).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
