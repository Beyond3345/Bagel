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
];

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
        if let Some(key) = key {
            conn.execute_batch(&Zeroizing::new(format!(
                "PRAGMA key = \"{}\";",
                raw_key(key).as_str()
            )))?;
        }
        conn.execute_batch("PRAGMA cipher_compatibility = 4;")?;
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

fn setup(conn: &Connection, key: Option<&Key>) -> Result<()> {
    if let Some(key) = key {
        conn.execute_batch(&Zeroizing::new(format!(
            "PRAGMA key = \"{}\";",
            raw_key(key).as_str()
        )))?;
    }
    // SQLCipher 4 settings stated outright: later SQLCipher releases changed the defaults.
    conn.execute_batch("PRAGMA cipher_compatibility = 4; PRAGMA foreign_keys = ON;")?;
    migrate(conn)?;
    crate::search::install(conn)?;
    crate::search::compose_old(conn)?;
    // sync's change triggers are TEMP: made again on every open while sync is on
    if crate::sync::is_on(conn)? {
        crate::sync::install(conn)?;
    }
    Ok(())
}

/// A data file as an older Bagel left it: the first `version` migrations, then its rows.
#[cfg(test)]
pub(crate) fn make_old(path: &Path, version: usize, rows: &str) {
    let conn = Connection::open(path).unwrap();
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
        return Err(Error::Rule(
            "This database was made by a newer Bagel. Update Bagel to open it.".into(),
        ));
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
/// Copies into a new file with `sqlcipher_export`, checks the copy, then swaps the two:
/// `rekey` cannot move between plain and encrypted.
pub fn set_encryption(path: &Path, from: Option<&Key>, to: Option<&Key>) -> Result<()> {
    let copy = sibling(path, "converting");
    let _ = std::fs::remove_file(&copy);
    {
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
    }
    // a failed copy may be readable where the data isn't, so it never stays
    verify(&copy, to, path, from)
        .and_then(|()| flush(&copy))
        .and_then(|()| Ok(std::fs::rename(&copy, path)?))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&copy);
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
mod tests {
    use super::*;

    #[test]
    fn new_ids_are_ordered_unique_and_json_safe() {
        let ids: Vec<i64> = (0..10_000).map(|_| new_id()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]));
        assert!(ids.iter().all(|&i| (1 << 32..1 << 53).contains(&i)));
    }

    #[test]
    #[cfg(unix)]
    fn a_drive_that_cannot_flush_is_no_error() {
        flush(Path::new("/dev/null")).unwrap();
        assert!(flush(Path::new("/dev/null/none")).is_err());
    }

    #[test]
    fn schema_refuses_what_the_plan_says() {
        let c = open_in_memory().unwrap();
        c.execute_batch(
            "INSERT INTO terms (id, year, name) VALUES (1, 'Year 2', 'Term 1');
             INSERT INTO courses (id, term_id, code, name, credits) VALUES (1, 1, 'CIVL2101', 'Structures', 3);
             INSERT INTO people (id, name) VALUES (1, 'Dr Sample');
             INSERT INTO letters (referee_id, status) VALUES (1, 'asked');",
        )
        .unwrap();
        let refused = |sql: &str| assert!(c.execute_batch(sql).is_err(), "{sql}");
        refused(
            "INSERT INTO courses (term_id, code, name, credits) VALUES (1, 'CIVL2101', 'Again', 3)",
        );
        refused(
            "INSERT INTO links (course_id, assessment_id, kind, path) VALUES (1, 1, 'folder', '/x')",
        );
        refused("INSERT INTO attachments (name, bytes, added) VALUES ('a', x'00', '2026-12-08')");
        refused("DELETE FROM terms WHERE id = 1");
        refused("DELETE FROM people WHERE id = 1");
        refused("INSERT INTO study (scale) VALUES ('9.9')");
        refused("INSERT INTO study (id, scale) VALUES (2, 'wam')");
        c.execute_batch("INSERT INTO study (scale) VALUES ('wam')")
            .unwrap();
        let version: i64 = c
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
    }

    #[test]
    fn plain_to_encrypted_and_back() {
        let dir = std::env::temp_dir().join(format!("bagel-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bagel.db");
        let _ = std::fs::remove_file(&path);
        open(&path, None)
            .unwrap()
            .execute_batch(
                "INSERT INTO terms (id, year, name) VALUES (1, 'Year 1', '學期一');
                 INSERT INTO courses (id, term_id, code, name, credits) VALUES (1, 1, 'AA100', 'Hydraulics', 3);
                 INSERT INTO search_index (area, row_id, text) VALUES ('course', 1, 'AA100 Hydraulics');",
            )
            .unwrap();
        let key = Key::new([7u8; 32]);

        set_encryption(&path, None, Some(&key)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(
            !bytes.starts_with(b"SQLite format 3"),
            "file is still plain"
        );
        assert!(open(&path, None).is_err(), "opened without the key");
        assert!(
            open(&path, Some(&Key::new([8u8; 32]))).is_err(),
            "opened with the wrong key"
        );
        let c = open(&path, Some(&key)).unwrap();
        let name: String = c
            .query_row("SELECT name FROM terms", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "學期一");
        assert_eq!(crate::search::search(&c, "hydrau").unwrap().len(), 1);
        drop(c);

        set_encryption(&path, Some(&key), None).unwrap();
        assert!(
            std::fs::read(&path)
                .unwrap()
                .starts_with(b"SQLite format 3")
        );
        let count: i64 = open(&path, None)
            .unwrap()
            .query_row("SELECT count(*) FROM terms", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;

    #[test]
    fn projects_migration_keeps_courses_and_their_children() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for sql in &MIGRATIONS[..8] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "PRAGMA user_version = 8;
             INSERT INTO terms (id, year, name) VALUES (1, 'Year 1', 'Semester 1');
             INSERT INTO courses (id, term_id, code, name, credits, folder) VALUES (7, 1, 'ELEC1010', 'Circuits', 3, 'ELEC 1010');
             INSERT INTO assessments (id, course_id, kind, title, weight, due, status)
               VALUES (5, 7, 'quiz', 'Quiz 1', 10, '2026-10-01T23:59', 'pending');
             INSERT INTO links (course_id, kind, path) VALUES (7, 'folder', 'x');",
        )
        .unwrap();
        migrate(&conn).unwrap();
        let (kind, folder): (String, String) = conn
            .query_row("SELECT kind, folder FROM courses WHERE id = 7", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((kind.as_str(), folder.as_str()), ("course", "ELEC 1010"));
        let h = crate::handin::get(&conn, 5).unwrap();
        assert_eq!(
            h,
            crate::handin::HandIn::default(),
            "010 adds empty columns"
        );
        let on: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(on, 1, "foreign keys are back on");
        // the children still point at the rebuilt table, so RESTRICT still holds
        assert!(
            conn.execute("DELETE FROM courses WHERE id = 7", [])
                .is_err()
        );
        assert_eq!(user_version(&conn).unwrap(), MIGRATIONS.len());
    }
}
