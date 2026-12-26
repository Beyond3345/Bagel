//! A folder that gets another name or another place, with every link inside following it.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension as _, params};

use super::{Folder, check_path, existing_folder, folder_name, folder_shared, names, root, unique};
use crate::links;
use crate::{Error, Result, courses};

/// Moves the folder on disk (when it exists), and runs `save` and repoints the links as one
/// change. When that fails the folder goes back.
pub(super) fn relocate(
    conn: &Connection,
    from: &Path,
    to: &Path,
    save: impl Fn() -> Result<()>,
) -> Result<()> {
    reachable(conn)?;
    let on_disk = from.exists();
    // a change of case only: both names are the one folder on macOS and Windows
    let is_same = on_disk && from.canonicalize().ok() == to.canonicalize().ok();
    if on_disk && to.exists() && !is_same {
        return Err(Error::Rule(format!(
            "{} already exists on this computer. Choose another name.",
            to.display()
        )));
    }
    if on_disk {
        std::fs::rename(from, to)?;
    }
    let result = links::atomic(conn, || {
        save()?;
        links::repoint(conn, &[(from.to_path_buf(), to.to_path_buf())])
    });
    if let Err(e) = result {
        if on_disk && std::fs::rename(to, from).is_err() {
            return Err(Error::Rule(format!(
                "Bagel couldn't save the change ({e}), and the folder is now {}. Move it back to {}.",
                to.display(),
                from.display()
            )));
        }
        return Err(e);
    }
    Ok(())
}

fn reachable(conn: &Connection) -> Result<()> {
    if let Some(root) = root(conn)?.filter(|r| !r.is_dir()) {
        return Err(Error::Rule(format!(
            "The University folder {} can't be reached. Connect its drive, or choose it again in Settings › Files.",
            root.display()
        )));
    }
    Ok(())
}

/// Moves a course to another term, with everything in it. Its organised folder goes along; when
/// it can't (this computer doesn't organise files), the note says so.
pub fn move_course(conn: &Connection, id: i64, term: i64) -> Result<Option<String>> {
    let c = courses::course(conn, id)?;
    if c.is_project() {
        return Err(Error::Rule("A project belongs to no term.".into()));
    }
    if c.term_id == Some(term) {
        return Ok(None);
    }
    let there: Option<String> = conn
        .query_row("SELECT name FROM terms WHERE id = ?1", [term], |r| r.get(0))
        .optional()?;
    let there = there.ok_or_else(|| Error::Rule("That term no longer exists.".into()))?;
    let save = |folder: Option<&str>| -> Result<()> {
        conn.execute(
            "UPDATE courses SET term_id = ?2, folder = ?3 WHERE id = ?1",
            params![id, term, folder],
        )
        .map_err(|e| {
            let taken = format!("{there} already has a course called {}.", c.code);
            courses::unique(e, &taken)
        })?;
        Ok(())
    };
    let folder: Option<String> =
        conn.query_row("SELECT folder FROM courses WHERE id = ?1", [id], |r| {
            r.get(0)
        })?;
    let Some(folder) = folder else {
        save(None)?;
        return Ok(None);
    };
    let mut taken = names(
        conn,
        "SELECT folder FROM courses WHERE term_id = ?1 AND folder IS NOT NULL",
        [term],
    )?;
    let Some(from) = super::course_dir(conn, id)? else {
        save(Some(&unique(&folder, &taken)))?;
        return Ok(Some(format!(
            "Its folder {folder} is not moved, because this computer doesn't organise files. Move it by hand if you keep one."
        )));
    };
    reachable(conn)?;
    if folder_shared(conn, Folder::Course(id))? {
        return Err(Error::Rule(format!(
            "Another course has the folder {folder} too, so it can't move. Remove the course you don't need first."
        )));
    }
    let Some(root) = root(conn)? else {
        return Ok(None); // `course_dir` gave a folder, so there is one
    };
    let parent = root.join(super::term_folder(conn, term)?);
    let name = if from.exists() {
        std::fs::create_dir_all(&parent)?;
        // a folder of the user's own with this name keeps it
        for e in std::fs::read_dir(&parent)?.flatten() {
            taken.extend(e.file_name().to_str().map(str::to_owned));
        }
        unique(&folder, &taken)
    } else {
        // perhaps already moved by hand
        existing_folder(conn, term, &c.code, &taken)?
            .unwrap_or_else(|| unique(&folder_name(&c.code), &taken))
    };
    let to = parent.join(&name);
    check_path(&to)?;
    relocate(conn, &from, &to, || save(Some(&name)))?;
    Ok(None)
}

/// Takes back what `place` did when saving failed after it: Bagel's record still has the old
/// place. Says where the file is if that fails too.
pub fn unplace(conn: &Connection, e: Error, src: &Path, dest: &Path, moved: bool) -> Error {
    let undone = if moved {
        std::fs::rename(dest, src)
            .or_else(|_| {
                // another disk
                std::fs::copy(dest, src)?;
                std::fs::remove_file(dest)
            })
            .map_err(Error::from)
            .and_then(|()| links::repoint(conn, &[(dest.to_path_buf(), src.to_path_buf())]))
    } else {
        std::fs::remove_file(dest).map_err(Error::from)
    };
    match undone {
        Ok(()) => e,
        Err(_) if src.is_file() => e,
        Err(_) => Error::Rule(format!("{e} The file is now at {}.", dest.display())),
    }
}
