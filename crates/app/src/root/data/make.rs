//! The change to the whole data file itself, made with the database closed, and what is said of it.

use std::path::Path;

use bagel_core::backup::{self, LockAfter, Restored};
use bagel_core::db::{self, Key};
use bagel_core::rusqlite::Connection;
use bagel_core::{files, links, lock, settings, sync};

use super::super::told::Told;
use super::{Change, SYNC_JOIN, SYNC_KEEP, SyncEntry, lock_words};

/// What is this computer's own, to keep it over a restore: its University folder and whether Bagel
/// organises it, and how it backs up: where to, how often, how it last went, and the tag that makes
/// its earlier automatic backups count towards the ones kept. One that isn't set is kept so: the
/// backup's own may turn automatic backups off.
pub(super) fn own_settings(conn: &Connection) -> Vec<(&'static str, Option<String>)> {
    [
        settings::BACKUP_FOLDER,
        settings::AUTO_BACKUP,
        settings::AUTO_BACKUP_TAG,
        settings::LAST_BACKUP,
        settings::AUTO_BACKUP_ERROR,
        settings::BASE_FOLDER,
        settings::ORGANISE,
    ]
    .into_iter()
    .filter_map(|k| Some((k, settings::get(conn, k).ok()?)))
    .collect()
}

/// Puts this computer's own settings into restored data.
fn put_back(conn: &Connection, own: &[(&str, Option<String>)]) {
    let has_base = |(k, v): &(&str, Option<String>)| *k == settings::BASE_FOLDER && v.is_some();
    let has_base = own.iter().any(has_base);
    for (name, value) in own {
        let done = match (*name, value.as_deref()) {
            // the backup's University folder may be another computer's, or where it was before
            (settings::BASE_FOLDER, Some(now)) => settings::get(conn, name).and_then(|old| {
                let moved = old.is_some_and(|old| !Path::new(&old).is_dir());
                links::set_base(conn, Path::new(now), moved)
            }),
            // none was chosen here yet: the backup's is better than none
            (settings::BASE_FOLDER | settings::ORGANISE, _) if !has_base => Ok(()),
            (_, value) => settings::set(conn, name, value),
        };
        if let Err(e) = done {
            tracing::error!(
                original = e.original(),
                "a setting was not kept over a restore"
            );
        }
    }
}

/// What to say when files will show as "not found" after a restore.
fn folder_words(conn: &Connection) -> Vec<String> {
    let mut lines = Vec::new();
    let base = settings::get(conn, settings::BASE_FOLDER).ok().flatten();
    if let Some(base) = base.filter(|b| !Path::new(b).is_dir()) {
        lines.push(format!(
            "The University folder {base} isn't there, so its files show as not found. Connect its drive, or choose the folder in Settings › Files."
        ));
    }
    let away = files::away(conn).unwrap_or_default();
    if !away.is_empty() {
        lines.push(format!(
            "These courses' folders aren't where this backup has them: {}. If you moved or renamed those courses since, do the same again in Bagel and their files are found.",
            away.join(", ")
        ));
    }
    lines
}

/// The change itself, with the database closed. `entry` and `own` are this computer's own, from
/// before: its place in the sync folder and its own settings. `current` is the key the data had.
/// Returns the key the data has now, if it is new.
pub(super) fn make(
    dir: &Path,
    change: Change,
    entry: Option<SyncEntry>,
    own: &[(&str, Option<String>)],
    current: Option<&Key>,
) -> bagel_core::Result<(Option<Key>, Told)> {
    let db_path = dir.join(db::FILE);
    match change {
        Change::Encrypt(true, key) => {
            lock::encrypt_db(&db_path, &key)?;
            let conn = lock::open_data(dir, Some(&key))?;
            let copies = backup::readable_copies(dir, &backup::folders(Some(&conn), dir));
            Ok((Some(key), Told::encrypted(copies)))
        }
        Change::Encrypt(false, key) => {
            lock::decrypt_db(&db_path, &key)?;
            let lines = vec!["The data file is ordinary SQLite again. The lock stays on.".into()];
            Ok((Some(key), Told::new("Encryption is off", lines)))
        }
        Change::Renew(old, password) => {
            let (key, recovery) = backup::renew(&db_path, &old, &password)?;
            Ok((Some(key), Told::renewed(recovery)))
        }
        Change::Restore { file, key } => {
            let was_encrypted = db::is_encrypted(&db_path).unwrap_or(false);
            let done = backup::restore(&file, &db_path, key.as_ref())?;
            let mut lines = Vec::new();
            // the data is restored whatever comes of this; Settings › Backup shows what it is
            if !own.is_empty()
                && let Ok(conn) = lock::open_data(dir, key.as_ref())
            {
                put_back(&conn, own);
                lines = folder_words(&conn);
            }
            // the identity this computer had; the one in the backup is not looked at
            let synced = entry.is_some() || done.sync_was_on;
            if let Some((root, key, id)) = entry {
                let _ = sync::vault::leave(&root, &key, &id);
            }
            // an older backup must not leave data readable that was encrypted until now
            let again = done.lock == LockAfter::KeptPlain
                && was_encrypted
                && current.is_some_and(|k| match lock::encrypt_db(&db_path, k) {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::error!(original = e.original(), "not encrypted again");
                        false
                    }
                });
            Ok((key, told_restored(&done, synced, lines, again)))
        }
    }
}

pub(super) fn told_restored(
    done: &Restored,
    sync_was_on: bool,
    about_folders: Vec<String>,
    encrypted_again: bool,
) -> Told {
    let mut lines = about_folders;
    if let Some(name) = done.kept.as_ref().and_then(|k| k.file_name()) {
        lines.push(format!(
            "Your data from before is kept in Bagel's data folder as {}. You can restore it like any backup.",
            name.to_string_lossy()
        ));
    }
    lines.push(if encrypted_again {
        "The backup was not encrypted, so Bagel has encrypted your data again. The lock stays on with your current password.".to_owned()
    } else {
        lock_words(done.lock).to_owned()
    });
    if sync_was_on {
        lines.push(format!(
            "Sync is off on this computer now, so check the restored data first. {SYNC_JOIN} To do that, choose Add a device on another computer, then join in Settings › Sync."
        ));
        lines.push(SYNC_KEEP.into());
    }
    Told::new("Backup restored", lines).with_copies(done.kept.clone().into_iter().collect())
}
