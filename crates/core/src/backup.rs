//! Back up to a folder and restore from a backup, plain or encrypted.
//!
//! A backup is a copy of the database file named `Bagel-YYYY-MM-DD-HHMM.db`. When the lock is
//! on, the lock file goes beside it as `Bagel-YYYY-MM-DD-HHMM.lock.json`: an encrypted backup
//! cannot be opened without it. Automatic backups (`auto`) add a tag to the name, and the copy
//! kept before a restore is named and laid out the same way, so either can be restored too.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chrono::NaiveDateTime;
use rusqlite::Connection;

use crate::db::{self, Key};
use crate::{Error, Result, lock, settings, sync};

pub mod auto;
mod before_update;
mod find;
mod job;
mod one_course;
mod renew;
pub(crate) use before_update::before_update;
pub use find::{Copy, folders, readable_copies, recent, space};
pub use job::Job;
pub use one_course::{InBackup, Opened};
pub use renew::renew;

const STAMP: &str = "%Y-%m-%d-%H%M";
/// A stamp's length: `2026-12-26-1405`.
const STAMP_LEN: usize = 15;
/// How the name of a copy ends while it is being made.
const HALF: &str = ".db.partial";
const KEPT: &str = "bagel-before-restore-";

/// Where a backup's lock file sits.
pub fn lock_beside(backup_file: &Path) -> PathBuf {
    backup_file.with_extension("lock.json")
}

/// Where backups go until a folder is chosen.
pub fn default_folder(dir: &Path) -> PathBuf {
    dir.join("Backups")
}

/// Starts a backup the person asked for into `folder`, which has to be there unless it is the
/// default one. `key` is the one the data is open with. Then [`Job::run`], then [`finish`].
pub fn start(conn: &Connection, db_path: &Path, folder: &Path, key: Option<&Key>) -> Result<Job> {
    Job::new(conn, db_path, folder.to_owned(), key, None)
}

/// Records a backup made by [`start`]: when, and its folder when that is one the person chose.
pub fn finish(conn: &Connection, db_path: &Path, file: &Path) -> Result<()> {
    auto::made_one(conn)?;
    let own = default_folder(db_path.parent().unwrap_or(Path::new(".")));
    match file.parent() {
        Some(folder) if folder != own => settings::set(
            conn,
            settings::BACKUP_FOLDER,
            Some(&folder.display().to_string()),
        ),
        _ => Ok(()),
    }
}

/// The whole backup at once, where waiting for it is no trouble.
pub fn backup(
    conn: &Connection,
    db_path: &Path,
    folder: &Path,
    key: Option<&Key>,
) -> Result<PathBuf> {
    let file = start(conn, db_path, folder, key)?.run()?;
    finish(conn, db_path, &file)?;
    Ok(file)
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
    let copied = fs::copy(from, &partial).map_err(Error::from);
    // on the disk before anything relies on it: a restore replaces the original next
    copied.and_then(|_| db::flush(&partial)).inspect_err(|_| {
        let _ = fs::remove_file(&partial);
    })?;
    let beside = lock_beside(target);
    match lock_file {
        Some(bytes) => {
            fs::write(&beside, bytes)?;
            db::flush(&beside)?;
        }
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
    /// The lock stays on with its current password; the restored data is encrypted, whether or not
    /// the current data is.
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

/// Checks that `backup_file` can be restored into `dir`, changing neither: it opens with `key`
/// (from [`lock::unlock_backup`], needed when it is encrypted), is whole, and isn't from a newer
/// Bagel.
pub fn check(backup_file: &Path, dir: &Path, key: Option<&Key>) -> Result<Checked> {
    // a cancelled check may still be running, and both would use the one name for the copy
    static COPY: Mutex<()> = Mutex::new(());
    let key = needed_key(backup_file, key)?;
    if !JOURNALS.iter().any(|j| suffixed(backup_file, j).exists()) {
        return describe(
            backup_file,
            dir,
            key,
            &db::open_backup(backup_file, key, false)?,
        );
    }
    // kept after a crash: SQLite has to undo the unfinished change first, so it gets a copy
    let _one = COPY.lock().unwrap_or_else(PoisonError::into_inner);
    let copy = db::sibling(&dir.join(db::FILE), CHECKING);
    remove_half(&copy);
    let checked = copy_with_journals(backup_file, &copy)
        .and_then(|()| db::open_backup(&copy, key, true))
        .and_then(|conn| describe(backup_file, dir, key, &conn));
    remove_half(&copy);
    checked
}

fn describe(
    backup_file: &Path,
    dir: &Path,
    key: Option<&Key>,
    conn: &Connection,
) -> Result<Checked> {
    let count = |sql: &str| -> Result<usize> {
        let n: i64 = conn.query_row(sql, [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    };
    // projects sit in the courses table since version 9
    let projects = count("SELECT count(*) FROM pragma_table_info('courses') WHERE name = 'kind'")?;
    Ok(Checked {
        made: made(backup_file),
        // the oldest backups have no settings table
        version: settings::get(conn, settings::BACKUP_VERSION).ok().flatten(),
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
        copy_with_journals(backup_file, &incoming)?;
        // the copy is checked, not the backup: this is the file that will be used
        db::open_backup(&incoming, key, true)?;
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
        // replayed onto the new one; until the swap the old file still needs it
        for j in JOURNALS {
            let journal = suffixed(db_path, j);
            if journal.exists() {
                fs::rename(&journal, parked(&journal))?;
            }
        }
        fs::rename(&incoming, db_path)?;
        for j in JOURNALS {
            // `recover` tries again
            let _ = fs::remove_file(parked(&suffixed(db_path, j)));
        }
        Ok(Restored {
            kept,
            lock: lock_state,
            sync_was_on,
        })
    };
    let done = prepare().inspect_err(|_| {
        // nothing was swapped, so this undoes it; what fails here is tried again at the next start
        let _ = recover(dir);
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
const CHECKING: &str = "checking";
const JOURNALS: [&str; 2] = ["-journal", "-wal"];

fn staged_lock(dir: &Path) -> PathBuf {
    db::sibling(&lock::lock_path(dir), INCOMING)
}

/// Where the old data's journal waits while the new file is swapped in.
fn parked(journal: &Path) -> PathBuf {
    db::sibling(journal, INCOMING)
}

/// Copies a backup and any journal left with it, for `SQLite` to work on.
fn copy_with_journals(from: &Path, to: &Path) -> Result<()> {
    // not `fs::copy`: a read-only backup would become a read-only database
    let copy = |from: &Path, to: &Path| -> Result<()> {
        std::io::copy(&mut fs::File::open(from)?, &mut fs::File::create(to)?)?;
        Ok(())
    };
    copy(from, to)?;
    for j in JOURNALS {
        let journal = suffixed(from, j);
        if journal.exists() {
            copy(&journal, &suffixed(to, j))?;
        }
    }
    Ok(())
}

/// Deletes a half-made copy and its journals.
fn remove_half(copy: &Path) {
    for j in JOURNALS {
        let _ = fs::remove_file(suffixed(copy, j));
    }
    let _ = fs::remove_file(copy);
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
/// installed, so a staged lock with no database waiting means the data is already swapped. The
/// same goes for the old data's journal: it goes back while the new database still waits.
pub fn recover(dir: &Path) -> Result<()> {
    let db_path = dir.join(db::FILE);
    let (incoming, staged) = (db::sibling(&db_path, INCOMING), staged_lock(dir));
    for j in JOURNALS {
        let journal = suffixed(&db_path, j);
        let parked = parked(&journal);
        if incoming.exists() && parked.exists() {
            fs::rename(&parked, &journal)?;
        } else {
            remove_if_there(&parked)?;
        }
    }
    if staged.exists() {
        if incoming.exists() {
            fs::remove_file(&staged)?;
        } else {
            lock::install(&staged, &lock::lock_path(dir))?;
        }
    }
    // half-made copies, of no use and perhaps readable
    for name in [
        INCOMING,
        CHECKING,
        one_course::READING,
        "converting",
        job::SNAPSHOT,
    ] {
        remove_half(&db::sibling(&db_path, name));
    }
    Ok(())
}

/// `<prefix><time>.db` in `dir`, numbered when there is one from this minute.
fn free_name(dir: &Path, prefix: &str) -> PathBuf {
    let name = format!("{prefix}{}", chrono::Local::now().format(STAMP));
    let mut path = dir.join(format!("{name}.db"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{name}-{n}.db"));
        n += 1;
    }
    path
}

/// Copies the data (its lock file and any journal with it) to a name of its own beside it.
fn keep_current(db_path: &Path) -> Result<Option<PathBuf>> {
    if !db_path.exists() {
        return Ok(None);
    }
    let dir = db_path.parent().unwrap_or(Path::new("."));
    let kept = free_name(dir, KEPT);
    let lock_file = lock::lock_path(dir);
    let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
    write_copy(db_path, lock_file.transpose()?.as_deref(), &kept)?;
    for j in JOURNALS {
        let journal = suffixed(db_path, j);
        if journal.exists() {
            let copy = suffixed(&kept, j);
            fs::copy(&journal, &copy)?;
            db::flush(&copy)?;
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
    sync::turn_off(conn)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_auto;
