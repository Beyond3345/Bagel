//! Back up to a folder and restore from a backup, plain or encrypted.
//!
//! A backup is a copy of the database file named `Bagel-YYYY-MM-DD-HHMM.db`. When the lock is
//! on, the lock file goes beside it as `Bagel-YYYY-MM-DD-HHMM.lock.json`: an encrypted backup
//! cannot be opened without it. Automatic backups (`auto`) add a tag to the name, and the copy
//! kept before a restore is named and laid out the same way, so either can be restored too.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use rusqlite::Connection;

use crate::db::{self, Key};
use crate::{Error, Result, lock, settings, sync};

pub mod auto;

const STAMP: &str = "%Y-%m-%d-%H%M";
/// A stamp's length: `2026-12-26-1405`.
const STAMP_LEN: usize = 15;
const KEPT: &str = "bagel-before-restore-";

/// Where a backup's lock file sits.
pub fn lock_beside(backup_file: &Path) -> PathBuf {
    backup_file.with_extension("lock.json")
}

/// Where backups go until a folder is chosen.
pub fn default_folder(dir: &Path) -> PathBuf {
    dir.join("Backups")
}

/// Copies the database (and the lock file, when the lock is on) into `folder`, and records
/// the time and folder in settings. Two backups in the same minute keep the later one.
pub fn backup(conn: &Connection, db_path: &Path, folder: &Path) -> Result<PathBuf> {
    ready_to_copy(conn)?;
    fs::create_dir_all(folder)?;
    let target = folder.join(format!("Bagel-{}.db", chrono::Local::now().format(STAMP)));
    let lock_file = lock::lock_path(db_path.parent().unwrap_or(Path::new(".")));
    let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
    write_copy(db_path, lock_file.transpose()?.as_deref(), &target)?;
    settings::set(conn, settings::LAST_BACKUP, Some(&now_text()))?;
    settings::set(
        conn,
        settings::BACKUP_FOLDER,
        Some(&folder.display().to_string()),
    )?;
    Ok(target)
}

/// The time as `settings::LAST_BACKUP` keeps it.
fn now_text() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string()
}

/// Leaves the database file whole and carrying this Bagel's version, ready to be copied.
fn ready_to_copy(conn: &Connection) -> Result<()> {
    settings::set(
        conn,
        settings::BACKUP_VERSION,
        Some(env!("CARGO_PKG_VERSION")),
    )?;
    // A no-op in the default journal mode; kept so a WAL file is never left out of a copy.
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    Ok(())
}

/// Copies `from` to `target` with `lock_file` beside it; `target` appears only once it is whole.
fn write_copy(from: &Path, lock_file: Option<&[u8]>, target: &Path) -> Result<()> {
    let partial = db::sibling(target, "partial");
    let copied = fs::copy(from, &partial).map(|_| ());
    copied.inspect_err(|_| {
        let _ = fs::remove_file(&partial);
    })?;
    let beside = lock_beside(target);
    match lock_file {
        Some(bytes) => fs::write(&beside, bytes)?,
        None if beside.exists() => fs::remove_file(&beside)?,
        None => {}
    }
    fs::rename(&partial, target)?;
    Ok(())
}

/// What the lock will be after a restore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAfter {
    /// The lock stays off and the data is not encrypted.
    Off,
    /// There was a lock, but its file can't be read: it is removed. The data is not encrypted.
    Removed,
    /// The lock stays on with its current password; the restored data is not encrypted.
    KeptPlain,
    /// The lock stays on with its current password and the data stays encrypted.
    KeptEncrypted,
    /// The backup brings its own lock: its password replaces any current one.
    FromBackup,
}

/// What a backup holds, for the person to recognise it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// When it was made: from its name, else from the file's own date.
    pub made: Option<NaiveDateTime>,
    /// The Bagel that made it; older ones didn't say.
    pub version: Option<String>,
    pub terms: usize,
    pub courses: usize,
    pub lock: LockAfter,
}

/// Checks that `backup_file` can be restored into `dir`, changing nothing: it opens with `key`
/// (from [`lock::unlock_backup`], needed when it is encrypted), is whole, and isn't from a newer
/// Bagel.
pub fn check(backup_file: &Path, dir: &Path, key: Option<&Key>) -> Result<Checked> {
    let key = needed_key(backup_file, key)?;
    let conn = db::open_backup(backup_file, key)?;
    let count = |sql: &str| -> Result<usize> {
        let n: i64 = conn.query_row(sql, [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    };
    // projects sit in the courses table since version 9
    let projects = count("SELECT count(*) FROM pragma_table_info('courses') WHERE name = 'kind'")?;
    Ok(Checked {
        made: made(backup_file),
        // the oldest backups have no settings table
        version: settings::get(&conn, settings::BACKUP_VERSION)
            .ok()
            .flatten(),
        terms: count("SELECT count(*) FROM terms")?,
        courses: count(if projects > 0 {
            "SELECT count(*) FROM courses WHERE kind = 'course'"
        } else {
            "SELECT count(*) FROM courses"
        })?,
        lock: lock_after(backup_file, dir, key)?,
    })
}

/// `key` when the backup is encrypted, nothing when it is plain.
fn needed_key<'a>(backup_file: &Path, key: Option<&'a Key>) -> Result<Option<&'a Key>> {
    if !backup_file.is_file() {
        return Err(Error::Rule(
            "That backup isn't there any more. Reconnect its drive, or choose another backup."
                .into(),
        ));
    }
    let encrypted = db::is_encrypted(backup_file)?;
    if encrypted && key.is_none() {
        return Err(Error::Rule(
            "This backup is encrypted. Enter the password from when it was made to restore it."
                .into(),
        ));
    }
    Ok(key.filter(|_| encrypted))
}

fn lock_after(backup_file: &Path, dir: &Path, key: Option<&Key>) -> Result<LockAfter> {
    let current = lock::lock_path(dir);
    match key {
        None if lock::usable(&current) => Ok(LockAfter::KeptPlain),
        None if current.exists() => Ok(LockAfter::Removed),
        None => Ok(LockAfter::Off),
        Some(key) if lock::key_fits(&current, key) => Ok(LockAfter::KeptEncrypted),
        Some(key) if lock::key_fits(&lock_beside(backup_file), key) => Ok(LockAfter::FromBackup),
        Some(_) => Err(Error::Rule(
            "The lock file that goes with this backup is missing or does not match it. \
             Put the backup's .lock.json file back beside it."
                .into(),
        )),
    }
}

/// The time in a backup's name, else when the file was last changed.
fn made(file: &Path) -> Option<NaiveDateTime> {
    let ends = |s: &str| stamp(s.get(s.len().checked_sub(STAMP_LEN)?..)?);
    let named = file.file_stem().and_then(|s| {
        let s = s.to_str()?;
        // `keep_current` numbers the copies of one minute
        ends(s).or_else(|| {
            ends(
                s.trim_end_matches(|c: char| c.is_ascii_digit())
                    .strip_suffix('-')?,
            )
        })
    });
    named.or_else(|| {
        let t = fs::metadata(file).ok()?.modified().ok()?;
        Some(chrono::DateTime::<chrono::Local>::from(t).naive_local())
    })
}

fn stamp(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, STAMP).ok()
}

/// What a restore did besides replacing the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Restored {
    /// The copy of the data as it was before.
    pub kept: Option<PathBuf>,
    pub lock: LockAfter,
    /// The backup was made with sync on. It is off now: this computer has to join again.
    pub sync_was_on: bool,
}

/// Replaces the database at `db_path` with `backup_file`, keeping the current one beside it as
/// `bagel-before-restore-<time>.db`. Close every connection to `db_path` first.
///
/// `key` opens an encrypted backup (from [`lock::unlock_backup`]); a plain backup ignores it.
/// When that isn't the current lock's key, the backup's lock file replaces the current one, so
/// the password is then the one from when the backup was made ([`LockAfter`]).
///
/// Until the new file is swapped in, any error leaves the data and the lock as they were. The
/// lock file follows the swap; [`recover`] finishes or undoes what a crash interrupts.
pub fn restore(backup_file: &Path, db_path: &Path, key: Option<&Key>) -> Result<Restored> {
    let dir = db_path.parent().unwrap_or(Path::new("."));
    recover(dir)?;
    let key = needed_key(backup_file, key)?;
    let lock_state = lock_after(backup_file, dir, key)?;
    let incoming = db::sibling(db_path, INCOMING);
    let (current_lock, staged) = (lock::lock_path(dir), staged_lock(dir));

    let prepare = || -> Result<Restored> {
        // not `fs::copy`: a read-only backup would become a read-only database
        std::io::copy(
            &mut fs::File::open(backup_file)?,
            &mut fs::File::create(&incoming)?,
        )?;
        // the copy is checked, not the backup: this is the file that will be used
        db::open_backup(&incoming, key)?;
        let conn = db::open(&incoming, key)?;
        let sync_was_on = sync::is_on(&conn)?;
        forget_sync(&conn)?;
        // the backup may be another computer's, whose automatic backups are not this one's to
        // delete
        settings::set(&conn, settings::AUTO_BACKUP_TAG, None)?;
        conn.close().map_err(|(_, e)| e)?;
        db::flush(&incoming)?;
        let kept = keep_current(db_path)?;
        if lock_state == LockAfter::FromBackup {
            lock::stage(&lock_beside(backup_file), &staged)?;
        }
        // a journal left by a crash belongs to the old file (it is kept with it) and would be
        // replayed onto the new one
        for j in JOURNALS {
            remove_if_there(&suffixed(db_path, j))?;
        }
        fs::rename(&incoming, db_path)?;
        Ok(Restored {
            kept,
            lock: lock_state,
            sync_was_on,
        })
    };
    let done = prepare().inspect_err(|_| {
        // the lock first: alone, it would look like a restore to finish
        let _ = fs::remove_file(&staged);
        let _ = fs::remove_file(&incoming);
    })?;
    match lock_state {
        LockAfter::FromBackup => lock::install(&staged, &current_lock).map_err(|_| {
            Error::Rule(
                "The data was restored, but its lock could not be put in place. Quit Bagel and \
                 open it again to finish."
                    .into(),
            )
        })?,
        // a lock file that can't be read (kept with the old data) would only be in the way
        LockAfter::Off | LockAfter::Removed => remove_if_there(&current_lock)?,
        // the flag is corrected at the next open if this fails
        LockAfter::KeptPlain | LockAfter::KeptEncrypted => {
            let _ = lock::mark_encrypted(&current_lock, key.is_some());
        }
    }
    Ok(done)
}

const INCOMING: &str = "restoring";
const JOURNALS: [&str; 2] = ["-journal", "-wal"];

fn staged_lock(dir: &Path) -> PathBuf {
    db::sibling(&lock::lock_path(dir), INCOMING)
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

fn remove_if_there(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Finishes or undoes what a crash interrupted, before the lock or the data is read. The new
/// database is renamed into place after the backup's lock file is staged and before that is
/// installed, so a staged lock with no database waiting means the data is already swapped.
pub fn recover(dir: &Path) -> Result<()> {
    let db_path = dir.join(db::FILE);
    let (incoming, staged) = (db::sibling(&db_path, INCOMING), staged_lock(dir));
    if staged.exists() {
        if incoming.exists() {
            fs::remove_file(&staged)?;
        } else {
            lock::install(&staged, &lock::lock_path(dir))?;
        }
    }
    // half-made copies, of no use and perhaps readable
    for name in [INCOMING, "converting", auto::SNAPSHOT] {
        let half = db::sibling(&db_path, name);
        for j in JOURNALS {
            let _ = fs::remove_file(suffixed(&half, j));
        }
        let _ = fs::remove_file(half);
    }
    Ok(())
}

/// Copies the data (its lock file and any journal with it) to a name of its own beside it.
fn keep_current(db_path: &Path) -> Result<Option<PathBuf>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let dir = db_path.parent().unwrap_or(Path::new("."));
    let name = format!("{KEPT}{}", chrono::Local::now().format(STAMP));
    let mut kept = dir.join(format!("{name}.db"));
    let mut n = 2;
    while kept.exists() {
        kept = dir.join(format!("{name}-{n}.db"));
        n += 1;
    }
    let lock_file = lock::lock_path(dir);
    let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
    write_copy(db_path, lock_file.transpose()?.as_deref(), &kept)?;
    for j in JOURNALS {
        let journal = suffixed(db_path, j);
        if journal.exists() {
            fs::copy(&journal, suffixed(&kept, j))?;
        }
    }
    Ok(Some(kept))
}

/// Takes the backup's sync identity out of a restored database. Its sequence numbers were used
/// again otherwise, so the other computers would ignore every new change, and one backup restored
/// on two computers would make them one device.
fn forget_sync(conn: &Connection) -> Result<()> {
    // without the folder, turning off leaves the sync folder alone: the backup may come from
    // another computer that still syncs under this identity
    settings::set(conn, sync::FOLDER, None)?;
    sync::turn_off(conn)?;
    conn.execute_batch(
        "DELETE FROM settings WHERE key LIKE 'sync.%';
         DELETE FROM sync_dirty; DELETE FROM sync_peers; DELETE FROM sync_pending;
         DELETE FROM sync_fields;",
    )?;
    Ok(())
}

/// The folders Bagel knows backups may be in: its own data folder, the default one, and the
/// chosen one.
pub fn folders(conn: Option<&Connection>, dir: &Path) -> Vec<PathBuf> {
    let chosen = conn.and_then(|c| settings::get(c, settings::BACKUP_FOLDER).ok().flatten());
    let mut out = vec![dir.to_owned(), default_folder(dir)];
    out.extend(chosen.map(PathBuf::from));
    // the same folder may be written in two ways
    let mut seen = Vec::new();
    out.retain(|f| {
        let real = f.canonicalize().unwrap_or_else(|_| f.clone());
        let new = !seen.contains(&real);
        seen.push(real);
        new
    });
    out
}

/// The files in `folders` that Bagel made as copies of its data, by name.
fn copies(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter_map(|f| fs::read_dir(f).ok())
        .flat_map(Iterator::flatten)
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let db = p.extension().is_some_and(|e| e == "db");
            (db && (name.starts_with("Bagel-") || name.starts_with(KEPT)))
                // the name older versions kept the data under
                || name == "bagel.db.before-restore"
        })
        .collect()
}

/// The newest backups in `folders`, to offer for a restore.
pub fn recent(folders: &[PathBuf], most: usize) -> Vec<(PathBuf, NaiveDateTime)> {
    let mut found: Vec<_> = copies(folders)
        .into_iter()
        .filter_map(|p| made(&p).map(|t| (p, t)))
        .collect();
    found.sort_by_key(|(_, made)| std::cmp::Reverse(*made));
    found.truncate(most);
    found
}

/// Copies of the data that can be read without a password, plus the folder of handed-in files
/// when it holds any: what stays readable after encryption is turned on.
pub fn readable_copies(dir: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = copies(folders);
    found.retain(|p| matches!(db::is_encrypted(p), Ok(false)));
    found.sort();
    let hand_in = dir.join("hand-in");
    if holds_a_file(&hand_in) {
        found.push(hand_in);
    }
    found
}

fn holds_a_file(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.any(|e| e.is_ok_and(|e| e.path().is_file() || holds_a_file(&e.path())))
    })
}

#[cfg(test)]
mod tests;
