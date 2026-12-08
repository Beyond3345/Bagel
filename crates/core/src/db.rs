//! The one SQLite file. Foreign keys on, default journal mode (one file), migrations by
//! `PRAGMA user_version`. With encryption on, the 32-byte key is `SQLCipher`'s raw key.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::{Error, Result};

pub type Key = [u8; 32];

/// Ordered migrations; index + 1 is the `user_version` each one leaves behind.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/001_schema.sql"),
    include_str!("migrations/002_steps.sql"),
    include_str!("migrations/003_settings.sql"),
    include_str!("migrations/004_link_labels.sql"),
    include_str!("migrations/005_cv.sql"),
];

pub fn open(path: &Path, key: Option<&Key>) -> Result<Connection> {
    let conn = Connection::open(path)?;
    setup(&conn, key)?;
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    setup(&conn, None)?;
    Ok(conn)
}

fn setup(conn: &Connection, key: Option<&Key>) -> Result<()> {
    if let Some(key) = key {
        conn.execute_batch(&format!("PRAGMA key = \"{}\";", raw_key(key)))?;
    }
    // SQLCipher 4 settings stated outright: later SQLCipher releases changed the defaults.
    conn.execute_batch("PRAGMA cipher_compatibility = 4; PRAGMA foreign_keys = ON;")?;
    migrate(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let version = usize::try_from(version).unwrap_or(usize::MAX);
    if version > MIGRATIONS.len() {
        return Err(Error::Rule(
            "This database was made by a newer Bagel. Update Bagel to open it.".into(),
        ));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(i + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn raw_key(key: &Key) -> String {
    use std::fmt::Write;
    let mut out = String::from("x'");
    for b in key {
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
        let attach_key = to.map_or_else(|| "''".to_owned(), |k| format!("\"{}\"", raw_key(k)));
        src.execute_batch(&format!(
            "ATTACH DATABASE '{}' AS converted KEY {attach_key};
             PRAGMA converted.cipher_compatibility = 4;
             SELECT sqlcipher_export('converted');
             PRAGMA converted.user_version = {};
             DETACH DATABASE converted;",
            copy.display().to_string().replace('\'', "''"),
            MIGRATIONS.len(),
        ))?;
    }
    verify(&copy, to, path, from)?;
    std::fs::rename(&copy, path)?;
    Ok(())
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
    if ok != "ok" || row_counts(&new)? != row_counts(&old)? {
        let _ = std::fs::remove_file(copy);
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

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        refused("INSERT INTO study (calendar, year_start, scale) VALUES ('quarter', 9, '4.3')");
        refused("INSERT INTO study (calendar, year_start, scale) VALUES ('semester', 1, '4.3')");
        refused(
            "INSERT INTO study (id, calendar, year_start, scale) VALUES (2, 'semester', 9, 'wam')",
        );
        c.execute_batch(
            "INSERT INTO study (calendar, year_start, scale) VALUES ('trimester', 2, 'wam')",
        )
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
            .execute_batch("INSERT INTO terms (year, name) VALUES ('Year 1', '學期一')")
            .unwrap();
        let key = [7u8; 32];

        set_encryption(&path, None, Some(&key)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert!(
            !bytes.starts_with(b"SQLite format 3"),
            "file is still plain"
        );
        assert!(open(&path, None).is_err(), "opened without the key");
        assert!(
            open(&path, Some(&[8u8; 32])).is_err(),
            "opened with the wrong key"
        );
        let name: String = open(&path, Some(&key))
            .unwrap()
            .query_row("SELECT name FROM terms", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "學期一");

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
