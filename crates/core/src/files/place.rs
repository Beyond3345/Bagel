//! Putting one file into a course's folder, and taking that back.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{check_path, ensure_course, folder_name};
use crate::{Error, Result, links};

/// Copies (or, when `move_it`, moves) a file into one of a course's subfolders, keeping its name
/// (`name (2).pdf` when taken). Other links to a moved file, and Library items with it, follow.
/// Returns where it now is.
pub fn place(
    conn: &Connection,
    file: &Path,
    course_id: i64,
    sub: &str,
    move_it: bool,
) -> Result<PathBuf> {
    let Some(dir) = ensure_course(conn, course_id)? else {
        return Err(Error::Rule(
            "Bagel isn't organising a University folder. Turn it on in Settings › Files.".into(),
        ));
    };
    let dir = dir.join(folder_name(sub));
    std::fs::create_dir_all(&dir)?;
    if file.parent() == Some(dir.as_path()) {
        return Ok(file.to_path_buf());
    }
    let name = file
        .file_name()
        .ok_or_else(|| Error::Rule("Choose a file, not a folder.".into()))?
        .to_string_lossy()
        .into_owned();
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name.as_str(), ""),
    };
    let dest = (1..10_000)
        .map(|i| {
            dir.join(if i == 1 {
                name.clone()
            } else {
                format!("{stem} ({i}){ext}")
            })
        })
        .find(|p| !p.exists())
        .unwrap_or_default();
    check_path(&dest)?;
    if !move_it {
        std::fs::copy(file, &dest)?;
        return Ok(dest);
    }
    move_file(file, &dest)?;
    let moved = [(file.to_path_buf(), dest.clone())];
    match links::atomic(conn, || links::repoint(conn, &moved)) {
        Ok(()) => Ok(dest),
        Err(e) => Err(undo_place(conn, e, file, &dest, true)),
    }
}

/// Takes back what `place` did when saving the rest failed, and returns the error to show: `e`,
/// with where the file is if this fails too.
pub fn undo_place(conn: &Connection, e: Error, src: &Path, dest: &Path, moved: bool) -> Error {
    if src == dest {
        return e; // it was there already
    }
    let undone = if moved {
        move_file(dest, src).map_err(Error::from).and_then(|()| {
            let back = [(dest.to_path_buf(), src.to_path_buf())];
            links::atomic(conn, || links::repoint(conn, &back))
        })
    } else {
        std::fs::remove_file(dest).map_err(Error::from)
    };
    match undone {
        Ok(()) => e,
        Err(_) if dest.exists() => {
            Error::Rule(format!("{e} The file is now at {}.", dest.display()))
        }
        Err(_) => Error::Rule(format!(
            "{e} Other links to {} may show as not found.",
            src.display()
        )),
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to).or_else(|_| {
        // another drive: copy, then remove the original only once the copy is whole
        std::fs::copy(from, to)?;
        std::fs::remove_file(from)
    })
}
