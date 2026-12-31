//! The copy kept before a new Bagel changes the data file to its version: an older Bagel refuses
//! the file from then on, so without the copy there would be no way back.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{default_folder, free_name, lock_beside, write_copy};
use crate::db::{self, Key};
use crate::{Error, Result, lock, settings};

/// Not the name of an automatic backup, so those never push it out.
pub(super) const PREFIX: &str = "Bagel-before-update-";

/// Keeps a checked copy of the data in `dir`, with its lock file, when opening it with this Bagel
/// would change it. It goes where the automatic backups go, or beside the data while that folder
/// is away. An error means there is no copy, and the data must not be opened.
pub(crate) fn before_update(dir: &Path, key: Option<&Key>) -> Result<Option<PathBuf>> {
    let db_path = dir.join(db::FILE);
    if !fs::metadata(&db_path).is_ok_and(|m| m.len() > 0) {
        return Ok(None);
    }
    let Some(conn) = db::open_outdated(&db_path, key)? else {
        return Ok(None);
    };
    keep(conn, &db_path, key).map(Some).map_err(|e| {
        Error::Rule(format!(
            "This version of Bagel has to update your data file, and couldn't keep a copy of it first. {e} Nothing was changed."
        ))
    })
}

fn keep(conn: Connection, db_path: &Path, key: Option<&Key>) -> Result<PathBuf> {
    if !db::is_whole(&conn)? {
        return Err(Error::Rule(
            "The data file is damaged. Restore a backup.".into(),
        ));
    }
    let dir = db_path.parent().unwrap_or(Path::new("."));
    // the oldest data has no settings table
    let chosen = settings::get(&conn, settings::BACKUP_FOLDER).ok().flatten();
    let folder = chosen
        .map(PathBuf::from)
        .filter(|f| f.is_dir())
        .unwrap_or_else(|| default_folder(dir));
    conn.close().map_err(|(_, e)| e)?;
    // a chosen folder can be there and still refuse
    copy_to(&folder, db_path, key).or_else(|e| {
        let own = default_folder(dir);
        if own == folder {
            return Err(e);
        }
        copy_to(&own, db_path, key)
    })
}

fn copy_to(folder: &Path, db_path: &Path, key: Option<&Key>) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let target = free_name(folder, PREFIX);
    let lock_file = lock::lock_path(db_path.parent().unwrap_or(Path::new(".")));
    let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
    write_copy(db_path, lock_file.transpose()?.as_deref(), &target)?;
    if db::open_backup(&target, key, false).is_err() {
        let _ = fs::remove_file(&target);
        let _ = fs::remove_file(lock_beside(&target));
        return Err(Error::Rule(format!(
            "The copy in {} could not be read back. Check that the disk works and has space.",
            folder.display()
        )));
    }
    Ok(target)
}
