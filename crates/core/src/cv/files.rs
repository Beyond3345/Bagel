//! Files kept inside the database: a certificate on a record, a reference letter, an
//! application's transcript. The one place Bagel copies a file instead of linking it.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::found;
use crate::files::folder_name;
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

/// The largest file kept inside Bagel: every one is in each backup and goes to your other computers.
pub const MAX_FILE: u64 = 20 * 1024 * 1024;

/// Attaches every file it can. The error names the ones that failed; choosing them all again adds
/// only what is missing.
pub fn attach_files(conn: &Connection, owner: FileOwner, files: &[PathBuf]) -> Result<()> {
    let failed: Vec<String> = files
        .iter()
        .filter_map(|f| attach_file(conn, owner, f).err())
        .map(|e| e.to_string())
        .collect();
    if failed.is_empty() {
        return Ok(());
    }
    let rest = match files.len() - failed.len() {
        0 => "",
        1 => " The other file was added.",
        _ => " The other files were added.",
    };
    Err(Error::Rule(format!("{}{rest}", failed.join(" "))))
}

/// Copies `file` into the database. The same file on the same owner is kept once.
pub fn attach_file(conn: &Connection, owner: FileOwner, file: &Path) -> Result<i64> {
    // the size first: a huge file is never read
    if std::fs::metadata(file).is_ok_and(|m| m.len() > MAX_FILE) {
        return Err(Error::Rule(format!(
            "{} is larger than 20 MB, the most Bagel keeps inside. Make it smaller, for example \
             by exporting the PDF at a lower quality, and choose it again.",
            file.file_name().unwrap_or(file.as_os_str()).display()
        )));
    }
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
    let same = conn
        .query_row(
            &format!("SELECT id FROM attachments WHERE {column} = ?1 AND name = ?2 AND bytes = ?3"),
            params![id, name, bytes],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(same) = same {
        return Ok(same);
    }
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
    Ok(new_id)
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

/// Saves a stored file at `path`, a place the user chose.
pub fn save_attachment(conn: &Connection, id: i64, path: &Path) -> Result<()> {
    let bytes: Vec<u8> = conn
        .query_row("SELECT bytes FROM attachments WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?
        .ok_or_else(|| Error::Rule("That file no longer exists.".into()))?;
    Ok(std::fs::write(path, bytes)?)
}

/// Saves all of an owner's files into a folder, under free names: nothing there is replaced.
pub fn save_attachments(conn: &Connection, owner: FileOwner, dir: &Path) -> Result<usize> {
    let files = attachments(conn, owner)?;
    for f in &files {
        let name = file_name(&f.name, f.id);
        let name = Path::new(&name);
        let stem = name.file_stem().unwrap_or_default().to_string_lossy();
        let end = (name.extension()).map_or_default(|e| format!(".{}", e.to_string_lossy()));
        let free = std::iter::once(dir.join(name))
            .chain((2..1000).map(|n| dir.join(format!("{stem} {n}{end}"))))
            .find(|p| !p.exists());
        let path = free.ok_or_else(|| {
            Error::Rule(format!(
                "That folder holds too many files called {}.",
                f.name
            ))
        })?;
        save_attachment(conn, f.id, &path)?;
    }
    Ok(files.len())
}

/// A stored name as a file name. Never trust it as a path; and a name from a Mac may have
/// characters that Windows refuses.
fn file_name(stored: &str, id: i64) -> String {
    let part = |p: Option<&std::ffi::OsStr>| p.map(|p| folder_name(&p.to_string_lossy()));
    let name = Path::new(stored);
    match (part(name.file_stem()), part(name.extension())) {
        (Some(stem), Some(ext)) => format!("{stem}.{ext}"),
        (Some(stem), None) => stem,
        _ => format!("file-{id}"),
    }
}

/// Writes a read-only copy into a folder of its own under `dir`, which only this user can open,
/// and returns its path. Read-only, so an edit there fails at once and isn't lost later.
pub fn write_attachment(conn: &Connection, id: i64, dir: &Path) -> Result<PathBuf> {
    let (name, bytes): (String, Vec<u8>) = conn
        .query_row(
            "SELECT name, bytes FROM attachments WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| Error::Rule("That file no longer exists.".into()))?;
    let own = dir.join(id.to_string());
    private_dir(dir)?;
    private_dir(&own)?;
    let path = own.join(file_name(&name, id));
    if std::fs::read(&path).is_ok_and(|there| there == bytes) {
        return Ok(path); // open already
    }
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    std::fs::write(&path, bytes)?;
    let mut only_read = std::fs::metadata(&path)?.permissions();
    only_read.set_readonly(true);
    std::fs::set_permissions(&path, only_read)?;
    Ok(path)
}

fn private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Deletes the copies `write_attachment` made in `dir`. One still open in another app on Windows
/// can't be deleted; the next call tries again.
pub fn clear_copies(dir: &Path) -> Result<()> {
    let folders = match std::fs::read_dir(dir) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let mut kept = None;
    for folder in folders.flatten() {
        #[cfg(windows)]
        for file in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            // Windows refuses to delete a read-only file
            if let Ok(m) = file.metadata() {
                let mut p = m.permissions();
                #[allow(clippy::permissions_set_readonly_false)] // Windows only
                p.set_readonly(false);
                let _ = std::fs::set_permissions(file.path(), p);
            }
        }
        if let Err(e) = std::fs::remove_dir_all(folder.path()) {
            kept = Some(e);
        }
    }
    match kept {
        Some(e) => Err(e.into()),
        None => Ok(std::fs::remove_dir(dir)?),
    }
}

pub fn remove_attachment(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM attachments WHERE id = ?1", [id])?,
        "That file",
    )
}
