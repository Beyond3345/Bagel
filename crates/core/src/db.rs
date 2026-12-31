//! The one SQLite file. Foreign keys on, default journal mode (one file), migrations by
//! `PRAGMA user_version`. With encryption on, the 32-byte key is `SQLCipher`'s raw key.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, ErrorCode, OpenFlags};
use zeroize::Zeroizing;

use crate::{Error, Result};

/// The lock's 32-byte key, wiped from memory when dropped.
pub type Key = Zeroizing<[u8; 32]>;

/// The database's file name in Bagel's data folder.
pub const FILE: &str = "bagel.db";

/// Ordered migrations; index + 1 is the `user_version` each one leaves behind.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/001_schema.sql"),
    include_str!("migrations/002_steps.sql"),
    include_str!("migrations/003_settings.sql"),
    include_str!("migrations/004_link_labels.sql"),
    include_str!("migrations/005_cv.sql"),
    include_str!("migrations/006_terms.sql"),
    include_str!("migrations/007_folders.sql"),
    include_str!("migrations/008_sync.sql"),
    include_str!("migrations/009_projects.sql"),
    include_str!("migrations/010_handin.sql"),
    include_str!("migrations/011_sync_safety.sql"),
    include_str!("migrations/012_archive.sql"),
    include_str!("migrations/013_more.sql"),
];

/// Why data from a newer Bagel isn't opened.
pub const NEWER: &str = "This database was made by a newer Bagel. Update Bagel to open it.";

/// Opens (and migrates) the database. With `key`, `PRAGMA key` is set before anything else.
pub fn open(path: &Path, key: Option<&Key>) -> Result<Connection> {
    let conn = Connection::open(path)?;
    setup(&conn, key).map_err(|e| plain_open_error(e, path, key))?;
    Ok(conn)
}

/// True when the file has no plain `SQLite` header, which for Bagel means `SQLCipher`.
pub fn is_encrypted(path: &Path) -> Result<bool> {
    use std::io::Read;
    let mut head = [0u8; 16];
    let n = std::fs::File::open(path)?.read(&mut head)?;
    Ok(n > 0 && head[..n] != b"SQLite format 3\0"[..n])
}

fn unreadable(e: &Error) -> bool {
    matches!(e, Error::Sql(rusqlite::Error::SqliteFailure(f, _))
        if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt))
}

/// Turns "file is not a database" into what it means for the person at the keyboard.
fn plain_open_error(e: Error, path: &Path, key: Option<&Key>) -> Error {
    if !unreadable(&e) {
        return e;
    }
    let encrypted = is_encrypted(path).unwrap_or(false);
    Error::Rule(
        match (key.is_some(), encrypted) {
            (true, true) => {
                "Your key does not open the data file. The file is damaged, or bagel-lock.json \
                 belongs to another one. Restore a backup."
            }
            (false, true) => {
                "The data file can't be read. Either it is damaged, or it is encrypted and its \
                 lock file (bagel-lock.json) is missing. Put the lock file back beside it, or \
                 restore a backup."
            }
            _ => "The data file is damaged or is not a Bagel database. Restore a backup.",
        }
        .into(),
    )
}

/// Opens a backup after checking that it is whole, a Bagel database, and from this Bagel or an
/// older one. Nothing is migrated. The backup itself is opened read-only; a working copy (`copy`)
/// may be written, so that `SQLite` can undo what a journal beside it says was unfinished.
pub(crate) fn open_backup(path: &Path, key: Option<&Key>, copy: bool) -> Result<Connection> {
    let flags = if copy {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let conn = Connection::open_with_flags(path, flags)?;
    let probe = || -> Result<bool> {
        unlock(&conn, key)?;
        let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(Error::Rule(
                "This backup is damaged. Choose another backup.".into(),
            ));
        }
        Ok(conn.query_row(
            "SELECT count(*) = 2 FROM sqlite_master WHERE type = 'table' AND name IN ('terms', 'courses')",
            [],
            |r| r.get(0),
        )?)
    };
    let ours = probe().map_err(|e| {
        if !unreadable(&e) {
            return e;
        }
        Error::Rule(
            if key.is_some() {
                "This backup can't be opened. It is damaged, or the lock file beside it belongs \
                 to another backup. Choose another backup."
            } else {
                "This file is damaged or isn't a Bagel backup. Choose another file."
            }
            .into(),
        )
    })?;
    let version = user_version(&conn)?;
    if !ours || version == 0 {
        return Err(Error::Rule(
            "This file isn't a Bagel backup. Choose another file.".into(),
        ));
    }
    if version > MIGRATIONS.len() {
        return Err(Error::Rule(
            "This backup was made by a newer Bagel. Update Bagel, then restore it.".into(),
        ));
    }
    Ok(conn)
}

/// The data file as it is, when opening it would change it to this Bagel's version. A file that
/// can't be read is left to `open`, which says why.
pub(crate) fn open_outdated(path: &Path, key: Option<&Key>) -> Result<Option<Connection>> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    let version = unlock(&conn, key).and_then(|()| user_version(&conn));
    match version {
        Err(e) if unreadable(&e) => Ok(None),
        v => Ok((1..MIGRATIONS.len()).contains(&v?).then_some(conn)),
    }
}

/// Whether every page of the open data can be read and makes sense.
pub(crate) fn is_whole(conn: &Connection) -> Result<bool> {
    match conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)) {
        Ok(s) => Ok(s == "ok"),
        Err(e) => {
            let e = Error::from(e);
            if unreadable(&e) { Ok(false) } else { Err(e) }
        }
    }
}

/// The same for a file that isn't open, such as a copy of the data. `key` may be the lock's while
/// the file is plain.
pub(crate) fn file_is_whole(path: &Path, key: Option<&Key>) -> Result<bool> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    unlock(&conn, key.filter(|_| is_encrypted(path).unwrap_or(true)))?;
    is_whole(&conn)
}

/// Rewrites the data file without what was deleted from it: that stayed readable in it, and in
/// every backup. Safe to stop at any point; not done to damaged data. That is looked for with a
/// connection of its own: `SQLCipher` refuses to write with one that has met a damaged page.
pub(crate) fn compact(conn: &Connection, path: &Path, key: Option<&Key>) -> Result<bool> {
    let whole = file_is_whole(path, key)?;
    if whole {
        conn.execute_batch("VACUUM")?;
    }
    Ok(whole)
}

/// `compact`, when a large data file is mostly holding room for what is gone.
pub(crate) fn compact_if_worth_it(conn: &Connection, path: &Path, key: Option<&Key>) -> Result<()> {
    let n = |what: &str| -> Result<i64> {
        Ok(conn.query_row(&format!("PRAGMA {what}"), [], |r| r.get(0))?)
    };
    let pages = n("page_count")?;
    if pages * n("page_size")? > 20 << 20 && n("freelist_count")? * 4 >= pages {
        compact(conn, path, key)?;
    }
    Ok(())
}

fn user_version(conn: &Connection) -> Result<usize> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(usize::try_from(v).unwrap_or(usize::MAX))
}

/// A new row's id, unique across devices and still in the order rows were added: 37 bits of
/// centiseconds since 2025 (until about 2068) then 16 random bits, so it sits in [2^32, 2^53)
/// (exact as a JSON number, far above the small ids rows had before sync). Never repeats or goes
/// backwards within this run, even for many rows in one centisecond.
pub fn new_id() -> i64 {
    use std::sync::atomic::{AtomicI64, Ordering};
    static LAST: AtomicI64 = AtomicI64::new(0);
    const EPOCH_MS: i64 = 1_735_689_600_000; // 2025-01-01T00:00Z
    let cs = (chrono::Utc::now().timestamp_millis() - EPOCH_MS).max(1) / 10;
    let mut b = [0u8; 2];
    // ponytail: a failed random source leaves 0; the per-run counter below still keeps ids unique here
    let _ = getrandom::fill(&mut b);
    let fresh = ((cs & ((1 << 37) - 1)) << 16) | i64::from(u16::from_le_bytes(b));
    let mut last = LAST.load(Ordering::Relaxed);
    loop {
        let id = fresh.max(last + 1);
        match LAST.compare_exchange(last, id, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return id,
            Err(seen) => last = seen,
        }
    }
}

pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    setup(&conn, None)?;
    Ok(conn)
}

/// Gives `SQLCipher` the key. Its version 4 settings are stated outright: later releases changed
/// the defaults.
pub(crate) fn unlock(conn: &Connection, key: Option<&Key>) -> Result<()> {
    if let Some(key) = key {
        conn.execute_batch(&Zeroizing::new(format!(
            "PRAGMA key = \"{}\";",
            raw_key(key).as_str()
        )))?;
    }
    conn.execute_batch("PRAGMA cipher_compatibility = 4;")?;
    Ok(())
}

/// What belongs to a row is looked up by it on every page, and by each deletion. Made on every
/// open like the search triggers, as a migration that rebuilds a table drops them.
const INDEXES: &str = "
CREATE INDEX IF NOT EXISTS by_course_assessments ON assessments(course_id);
CREATE INDEX IF NOT EXISTS by_assessment_steps ON steps(assessment_id);
CREATE INDEX IF NOT EXISTS by_course_links ON links(course_id);
CREATE INDEX IF NOT EXISTS by_assessment_links ON links(assessment_id);
CREATE INDEX IF NOT EXISTS by_application_links ON links(application_id);
CREATE INDEX IF NOT EXISTS by_item_uses ON library_uses(item_id);
CREATE INDEX IF NOT EXISTS by_course_uses ON library_uses(course_id);
CREATE INDEX IF NOT EXISTS by_assessment_uses ON library_uses(assessment_id);
CREATE INDEX IF NOT EXISTS by_entry_attachments ON attachments(entry_id);
CREATE INDEX IF NOT EXISTS by_letter_attachments ON attachments(letter_id);
CREATE INDEX IF NOT EXISTS by_application_attachments ON attachments(application_id);
CREATE INDEX IF NOT EXISTS by_section_entries ON cv_entries(section_id);
CREATE INDEX IF NOT EXISTS by_parent_entries ON cv_entries(parent_id);
CREATE INDEX IF NOT EXISTS by_course_classes ON classes(course_id);
CREATE INDEX IF NOT EXISTS by_application_items ON application_items(application_id);
CREATE INDEX IF NOT EXISTS by_entry_items ON application_items(entry_id);
";

fn setup(conn: &Connection, key: Option<&Key>) -> Result<()> {
    unlock(conn, key)?;
    // what is deleted is overwritten, or it could still be read in the file and its backups
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;")?;
    migrate(conn)?;
    crate::search::install(conn)?;
    crate::search::renew_old(conn)?;
    crate::library::renew_old(conn)?;
    conn.execute_batch(INDEXES)?;
    conn.set_prepared_statement_cache_capacity(128);
    // sync's change triggers are TEMP: made again on every open while sync is on
    if crate::sync::is_on(conn)? {
        crate::sync::install(conn)?;
    }
    Ok(())
}

/// A data file as an older Bagel left it, encrypted with `key`: the first `version` migrations, then
/// its rows.
#[cfg(test)]
pub(crate) fn make_old(path: &Path, key: Option<&Key>, version: usize, rows: &str) {
    let conn = Connection::open(path).unwrap();
    unlock(&conn, key).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    for sql in &MIGRATIONS[..version] {
        conn.execute_batch(sql).unwrap();
    }
    conn.execute_batch(rows).unwrap();
    conn.pragma_update(None, "user_version", i64::try_from(version).unwrap())
        .unwrap();
}

fn migrate(conn: &Connection) -> Result<()> {
    let version = user_version(conn)?;
    if version > MIGRATIONS.len() {
        return Err(Error::Rule(NEWER.into()));
    }
    if version == MIGRATIONS.len() {
        return Ok(());
    }
    // A migration that rebuilds a parent table (009 rebuilds courses) must run with foreign keys
    // off, or dropping the old table would trip every RESTRICT. Checked before each commit.
    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let r = run_migrations(conn, version);
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    r
}

fn run_migrations(conn: &Connection, version: usize) -> Result<()> {
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        let broken: i64 =
            tx.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })?;
        if broken > 0 {
            return Err(Error::Rule(format!(
                "Updating the data file broke {broken} links between records. Nothing was changed; restore a backup if this repeats."
            )));
        }
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(i + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn raw_key(key: &Key) -> Zeroizing<String> {
    use std::fmt::Write;
    let mut out = Zeroizing::new(String::from("x'"));
    for b in key.iter() {
        let _ = write!(out, "{b:02x}");
    }
    out.push('\'');
    out
}

/// Turns encryption on (`to = Some`) or off (`to = None`) for the file at `path`.
pub fn set_encryption(path: &Path, from: Option<&Key>, to: Option<&Key>) -> Result<()> {
    let copy = sibling(path, "converting");
    converted(path, from, &copy, to)?;
    std::fs::rename(&copy, path).map_err(|e| {
        let _ = std::fs::remove_file(&copy);
        e.into()
    })
}

/// Makes `copy` hold the same data under another key, or none, with `sqlcipher_export` (`rekey`
/// cannot move between plain and encrypted), checked and on the disk.
pub(crate) fn converted(
    path: &Path,
    from: Option<&Key>,
    copy: &Path,
    to: Option<&Key>,
) -> Result<()> {
    let _ = std::fs::remove_file(copy);
    let export = || -> Result<()> {
        let src = open(path, from)?;
        let attach_key = to.map_or_else(
            || Zeroizing::new("''".to_owned()),
            |k| Zeroizing::new(format!("\"{}\"", raw_key(k).as_str())),
        );
        src.execute_batch(&Zeroizing::new(format!(
            "ATTACH DATABASE '{}' AS converted KEY {};
             PRAGMA converted.cipher_compatibility = 4;
             SELECT sqlcipher_export('converted');
             PRAGMA converted.user_version = {};
             DETACH DATABASE converted;",
            copy.display().to_string().replace('\'', "''"),
            attach_key.as_str(),
            MIGRATIONS.len(),
        )))?;
        Ok(())
    };
    // a failed copy may be readable where the data isn't, so it never stays
    export()
        .and_then(|()| verify(copy, to, path, from))
        .and_then(|()| flush(copy))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(copy);
        })
}

/// The copy must open with its new key, pass the integrity check and hold the same rows.
fn verify(
    copy: &Path,
    key: Option<&Key>,
    original: &Path,
    original_key: Option<&Key>,
) -> Result<()> {
    let new = open(copy, key)?;
    let ok: String = new.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    let old = open(original, original_key)?;
    if ok != "ok"
        || user_version(&new)? != user_version(&old)?
        || row_counts(&new)? != row_counts(&old)?
    {
        return Err(Error::Rule(
            "The converted copy did not match. Nothing was changed; your data is as it was.".into(),
        ));
    }
    Ok(())
}

fn row_counts(conn: &Connection) -> Result<Vec<(String, i64)>> {
    let mut names = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'search_index_%' \
         AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )?;
    let names: Vec<String> = names
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    names
        .into_iter()
        .map(|n| {
            let count =
                conn.query_row(&format!("SELECT count(*) FROM \"{n}\""), [], |r| r.get(0))?;
            Ok((n, count))
        })
        .collect()
}

/// The system's codes for "this drive can't flush" (`EINVAL`, `ENODEV`, `ENOTTY`, `ENOTSUP`
/// and the like).
const CANT_FLUSH: &[i32] = if cfg!(windows) {
    &[1, 50]
} else if cfg!(target_os = "macos") {
    &[19, 22, 25, 45, 102]
} else {
    &[22, 38, 95]
};

/// Waits until the file is on the disk, so a power cut after the swap can't leave half of it.
pub(crate) fn flush(path: &Path) -> Result<()> {
    // Windows flushes only a file opened for writing; elsewhere a read-only copy is flushed too
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(cfg!(windows))
        .open(path)?;
    match file.sync_all() {
        // some network drives can't be asked to flush, which says nothing about the copy
        Err(e) if e.raw_os_error().is_some_and(|n| CANT_FLUSH.contains(&n)) => Ok(()),
        r => Ok(r?),
    }
}

pub(crate) fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests;
