use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("bagel-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn password_recovery_and_change() {
    let dir = temp_dir("lock");
    assert_eq!(lock_state(&dir).unwrap(), LockState::default());
    assert!(turn_on_lock(&dir, "  ").is_err());
    let recovery = turn_on_lock(&dir, "correct horse").unwrap();
    assert_eq!(recovery.len(), 39);
    assert!(recovery.split('-').all(|g| g.len() == 4));
    assert!(turn_on_lock(&dir, "again").is_err(), "turned on twice");
    let state = lock_state(&dir).unwrap();
    assert!(state.on && !state.encrypted && !state.touch_id);
    assert_eq!(state.idle_minutes, Some(15));

    let key = unlock(&dir, "correct horse").unwrap();
    assert!(unlock(&dir, "wrong").is_err());
    let typed = recovery.to_lowercase().replace('-', " ");
    assert_eq!(*unlock_with_recovery(&dir, &typed).unwrap(), *key);
    assert!(unlock_with_recovery(&dir, "0000-0000").is_err());

    change_password(&dir, &key, "battery staple").unwrap();
    assert!(unlock(&dir, "correct horse").is_err());
    assert_eq!(*unlock(&dir, "battery staple").unwrap(), *key);
    assert!(change_password(&dir, &Key::new([1; 32]), "x").is_err());

    let fresh = new_recovery_key(&dir, &key).unwrap();
    assert!(unlock_with_recovery(&dir, &recovery).is_err());
    assert_eq!(*unlock_with_recovery(&dir, &fresh).unwrap(), *key);

    set_idle_minutes(&dir, Some(5)).unwrap();
    assert_eq!(lock_state(&dir).unwrap().idle_minutes, Some(5));
    set_idle_minutes(&dir, None).unwrap();
    assert_eq!(lock_state(&dir).unwrap().idle_minutes, None);

    let text = std::fs::read_to_string(lock_path(&dir)).unwrap();
    assert!(
        !text.contains(&hex(key.as_ref())),
        "key written in the clear"
    );

    turn_off_lock(&dir).unwrap();
    assert!(!lock_state(&dir).unwrap().on);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn encryption_needs_the_lock_and_switches_both_ways() {
    let dir = temp_dir("switch");
    let db_path = dir.join("bagel.db");
    db::open(&db_path, None)
        .unwrap()
        .execute_batch(
            "INSERT INTO terms (year, name) VALUES ('Year 1', 'Term 1'), ('Year 1', 'Term 2');
             INSERT INTO people (name) VALUES ('Dr Sample');",
        )
        .unwrap();
    let stray = Key::new([3; 32]);
    assert!(
        encrypt_db(&db_path, &stray).is_err(),
        "encrypted with no lock"
    );

    turn_on_lock(&dir, "pw").unwrap();
    let key = unlock(&dir, "pw").unwrap();
    assert!(
        encrypt_db(&db_path, &stray).is_err(),
        "a key from elsewhere"
    );
    encrypt_db(&db_path, &key).unwrap();
    assert!(db::is_encrypted(&db_path).unwrap());
    assert!(lock_state(&dir).unwrap().encrypted);
    assert!(db::open(&db_path, None).is_err());
    let wrong = db::open(&db_path, Some(&stray)).unwrap_err().to_string();
    assert!(wrong.contains("does not open"), "{wrong}");
    let c = db::open(&db_path, Some(&key)).unwrap();
    let n: i64 = c
        .query_row("SELECT count(*) FROM terms", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 2);
    drop(c);
    assert!(turn_off_lock(&dir).is_err(), "lock off while encrypted");

    decrypt_db(&db_path, &key).unwrap();
    assert!(!db::is_encrypted(&db_path).unwrap());
    assert!(!lock_state(&dir).unwrap().encrypted);
    let n: i64 = db::open(&db_path, None)
        .unwrap()
        .query_row("SELECT count(*) FROM people", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    turn_off_lock(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hex_and_recovery_format() {
    assert_eq!(unhex(&hex(&[0, 15, 255])).unwrap(), vec![0, 15, 255]);
    assert!(unhex("abc").is_none());
    assert_eq!(*normalise("ilo0-ab cd"), "1100ABCD");
    let r = new_recovery().unwrap();
    assert!(r.chars().all(|c| c == '-' || BASE32.contains(&(c as u8))));
    assert_eq!(*normalise(&r), r.replace('-', ""));
}
