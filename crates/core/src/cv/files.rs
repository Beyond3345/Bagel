//! Files kept inside the database: a certificate on a record, a reference letter, an
//! application's transcript. The one place Bagel copies a file instead of linking it.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::found;
use crate::{Error, Result};

/// What a file belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOwner {
    Entry(i64),
    Letter(i64),
    Application(i64),
}

impl FileOwner {
    fn column(self) -> (&'static str, i64) {
        match self {
            Self::Entry(id) => ("entry_id", id),
            Self::Letter(id) => ("letter_id", id),
            Self::Application(id) => ("application_id", id),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub id: i64,
    pub name: String,
    /// In bytes, for "96 KB".
    pub size: i64,
    /// `YYYY-MM-DD`
    pub added: String,
}

/// Copies `file` into the database.
pub fn attach_file(conn: &Connection, owner: FileOwner, file: &Path) -> Result<i64> {
    let bytes = std::fs::read(file).map_err(|_| {
        Error::Rule(format!(
            "The file {} could not be read. Check it still exists and choose it again.",
            file.display()
        ))
    })?;
    let name = file
        .file_name()
        .map_or_else(|| "file".to_owned(), |n| n.to_string_lossy().into_owned());
    let (column, id) = owner.column();
    let new_id = crate::db::new_id();
    conn.execute(
        &format!(
            "INSERT INTO attachments (id, {column}, name, bytes, added) VALUES (?5, ?1, ?2, ?3, ?4)"
        ),
        params![
            id,
            name,
            bytes,
            chrono::Local::now()
                .date_naive()
                .format("%Y-%m-%d")
                .to_string(),
            new_id
        ],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(f, _)
            if f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY =>
        {
            Error::Rule("What this file was added to no longer exists.".into())
        }
        e => e.into(),
    })?;
    Ok(conn.last_insert_rowid())
}

pub fn attachments(conn: &Connection, owner: FileOwner) -> Result<Vec<Attachment>> {
    let (column, id) = owner.column();
    let mut st = conn.prepare(&format!(
        "SELECT id, name, length(bytes), added FROM attachments WHERE {column} = ?1 ORDER BY id"
    ))?;
    Ok(st
        .query_map([id], |r| {
            Ok(Attachment {
                id: r.get(0)?,
                name: r.get(1)?,
                size: r.get(2)?,
                added: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Writes a copy into `dir` (a cache folder the app opens it from) and returns its path. An
/// existing copy of the same name is replaced.
pub fn write_attachment(conn: &Connection, id: i64, dir: &Path) -> Result<PathBuf> {
    let (name, bytes): (String, Vec<u8>) = conn
        .query_row(
            "SELECT name, bytes FROM attachments WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| Error::Rule("That file no longer exists.".into()))?;
    // The stored name is a file name, but never trust it as a path.
    let name = Path::new(&name).file_name().map_or_else(
        || format!("file-{id}"),
        |n| n.to_string_lossy().into_owned(),
    );
    std::fs::create_dir_all(dir)?;
    let path = dir.join(name);
    std::fs::write(&path, bytes)?;
    Ok(path)
}

pub fn remove_attachment(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM attachments WHERE id = ?1", [id])?,
        "That file",
    )
}
