//! Back up to a folder and restore from a backup, plain or encrypted.
//!
//! A backup is a copy of the database file named `Bagel-YYYY-MM-DD-HHMM.db`. When the lock is
//! on, the lock file goes beside it as `Bagel-YYYY-MM-DD-HHMM.lock.json`: an encrypted backup
//! cannot be opened without it.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::db::{self, Key};
use crate::{Error, Result, lock, settings};

/// Where a backup's lock file sits.
pub fn lock_beside(backup_file: &Path) -> PathBuf {
    backup_file.with_extension("lock.json")
}

/// Copies the database (and the lock file, when the lock is on) into `folder`, and records
/// the time and folder in settings. Two backups in the same minute keep the later one.
pub fn backup(conn: &Connection, db_path: &Path, folder: &Path) -> Result<PathBuf> {
    // A no-op in the default journal mode; kept so a WAL file is never left out of a copy.
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    fs::create_dir_all(folder)?;
    let now = chrono::Local::now();
    let target = folder.join(format!("Bagel-{}.db", now.format("%Y-%m-%d-%H%M")));
    let partial = db::sibling(&target, "partial");
    fs::copy(db_path, &partial)?;
    fs::rename(&partial, &target)?;
    let lock_file = lock::lock_path(db_path.parent().unwrap_or(Path::new(".")));
    let beside = lock_beside(&target);
    if lock_file.exists() {
        fs::copy(&lock_file, &beside)?;
    } else if beside.exists() {
        fs::remove_file(&beside)?;
    }
    settings::set(
        conn,
        settings::LAST_BACKUP,
        Some(&now.format("%Y-%m-%dT%H:%M").to_string()),
    )?;
    settings::set(
        conn,
        settings::BACKUP_FOLDER,
        Some(&folder.display().to_string()),
    )?;
    Ok(target)
}

/// Replaces the database at `db_path` with `backup_file`, keeping the current one as
/// `bagel.db.before-restore`. Close every connection to `db_path` first.
///
/// `key` opens an encrypted backup: the current session's key when the backup was made with
/// this lock, or [`lock::unlock_backup`]'s when it was not (another computer, or a lock that
/// was turned off since). In that second case the backup's lock file replaces the current one,
/// so the password is then the one from when the backup was made. A plain backup ignores `key`.
pub fn restore(backup_file: &Path, db_path: &Path, key: Option<&Key>) -> Result<()> {
    let encrypted = db::is_encrypted(backup_file)?;
    let key = key.filter(|_| encrypted);
    if encrypted && key.is_none() {
        return Err(Error::Rule(
            "This backup is encrypted. Enter the password from when it was made to restore it."
                .into(),
        ));
    }
    db::check_readable(backup_file, key)?;

    let current_lock = lock::lock_path(db_path.parent().unwrap_or(Path::new(".")));
    let backup_lock = lock_beside(backup_file);
    let take_backup_lock = match key {
        Some(key) if !lock::key_fits(&current_lock, key) => {
            if !lock::key_fits(&backup_lock, key) {
                return Err(Error::Rule(
                    "The lock file that goes with this backup is missing or does not match it. \
                     Put the backup's .lock.json file back beside it."
                        .into(),
                ));
            }
            true
        }
        _ => false,
    };

    // ponytail: a hot journal left by a crashed session would be replayed onto the restored
    // file; the app closes its connection cleanly before calling this.
    let incoming = db::sibling(db_path, "restoring");
    fs::copy(backup_file, &incoming)?;
    if db_path.exists() {
        fs::copy(db_path, db::sibling(db_path, "before-restore"))?;
    }
    fs::rename(&incoming, db_path)?;

    if take_backup_lock {
        if current_lock.exists() {
            fs::copy(&current_lock, db::sibling(&current_lock, "before-restore"))?;
        }
        lock::install(&backup_lock, &current_lock)?;
    } else if current_lock.exists() {
        lock::mark_encrypted(&current_lock, encrypted)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bagel-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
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
        let folder = dir.join("Backups");
        let conn = db::open(&db_path, None).unwrap();
        conn.execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', '學期一')")
            .unwrap();
        let file = backup(&conn, &db_path, &folder).unwrap();
        assert!(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Bagel-")
        );
        assert!(!lock_beside(&file).exists());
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

        restore(&file, &db_path, None).unwrap();
        assert_eq!(terms(&db_path, None), 1);
        assert_eq!(terms(&db::sibling(&db_path, "before-restore"), None), 2);

        let newer = dir.join("newer.db");
        fs::copy(&file, &newer).unwrap();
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
        let file = backup(&conn, &db_path, &folder).unwrap();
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
        assert!(lock::unlock_backup(&file, "wrong").is_err());
        let backup_key = lock::unlock_backup(&file, "pw").unwrap();
        restore(&file, &other_db, Some(&backup_key)).unwrap();
        let state = lock::lock_state(&other).unwrap();
        assert!(state.on && state.encrypted && !state.touch_id);
        let unlocked = lock::unlock(&other, "pw").unwrap();
        assert_eq!(terms(&other_db, Some(&unlocked)), 1);

        // A plain backup restored over an encrypted install leaves the lock on, unencrypted.
        lock::decrypt_db(&db_path, &key).unwrap();
        let conn = db::open(&db_path, None).unwrap();
        let plain = backup(&conn, &db_path, &dir.join("Plain")).unwrap();
        drop(conn);
        lock::encrypt_db(&db_path, &key).unwrap();
        restore(&plain, &db_path, Some(&key)).unwrap();
        assert!(!lock::lock_state(&dir).unwrap().encrypted);
        assert_eq!(terms(&db_path, None), 1);

        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&other).unwrap();
    }
}
