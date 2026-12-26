use super::*;

#[test]
fn a_restore_says_what_was_kept_and_what_happened_to_sync() {
    let done = Restored {
        kept: Some("/data/bagel-before-restore-2026-12-26-1405.db".into()),
        lock: LockAfter::FromBackup,
        sync_was_on: false,
    };
    let text = |sync| told_restored(&done, sync).lines().join(" ");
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
    let conn = lock::open_data(&dir, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("aaaa")).unwrap();
    // the first backup is copied before its folder is noted
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b")).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, Some("daily")).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP_TAG, Some("bbbb")).unwrap();
    let own = own_backups(&conn);
    assert_eq!(own.len(), 3);
    drop(conn);
    for (own, folder, tag) in [(&own[..], true, Some("bbbb")), (&[], false, None)] {
        let (file, key) = (file.clone(), None);
        make(&dir, Change::Restore { file, key }, None, own).unwrap();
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
    let conn = lock::open_data(&dir, None).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, Some("off")).unwrap();
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b")).unwrap();
    settings::set(&conn, settings::AUTO_BACKUP, None).unwrap();
    let own = own_backups(&conn);
    drop(conn);
    make(&dir, Change::Restore { file, key: None }, None, &own).unwrap();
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
    let conn = lock::open_data(&dir, None).unwrap();
    let file = backup::backup(&conn, &dir.join(db::FILE), &dir.join("b")).unwrap();
    sync::turn_on(&conn, &dir.join("shared"), "A").unwrap();
    let entry = sync_entry(&conn).unwrap();
    let (root, sync_key, id) = entry.clone();
    assert!(sync::vault::device(&root, &sync_key, &id).is_some());
    drop(conn);
    make(&dir, Change::Restore { file, key: None }, Some(entry), &[]).unwrap();
    assert!(sync::vault::device(&root, &sync_key, &id).is_none());
    assert!(!sync::is_on(&lock::open_data(&dir, None).unwrap()).unwrap());
    std::fs::remove_dir_all(&dir).unwrap();
}
