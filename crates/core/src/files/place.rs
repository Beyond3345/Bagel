//! Putting one file into a course's folder, and taking that back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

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
    std::fs::create_dir_all(&dir).map_err(|e| Error::file(&dir, "made", &e))?;
    // as it was given: `undo_place` must see that nothing was copied or moved
    let given = file;
    let file = &links::base(conn)?.map_or_else(|| file.to_path_buf(), |b| links::through(&b, file));
    let there = |p: &Path| links::strip_base(&dir, p).is_some_and(|rest| rest.is_empty());
    if file.parent().is_some_and(there) {
        return Ok(given.to_path_buf());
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
        copy_whole(file, &dest)?;
        return Ok(dest);
    }
    move_file(file, &dest)?;
    // a link may be stored either way
    let moved = [
        (file.clone(), dest.clone()),
        (given.to_path_buf(), dest.clone()),
    ];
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
        move_back(conn, src, dest)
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

/// Moves a file that `place` moved back to where it was, with everything linked to it.
pub fn move_back(conn: &Connection, src: &Path, dest: &Path) -> Result<()> {
    if src.exists() {
        return Err(Error::Rule(format!(
            "There is another file at {} now, so this one stays at {}.",
            src.display(),
            dest.display()
        )));
    }
    move_file(dest, src)?;
    let back = [(dest.to_path_buf(), src.to_path_buf())];
    links::atomic(conn, || links::repoint(conn, &back)).inspect_err(|_| {
        // the links still name the course's folder
        let _ = move_file(src, dest);
    })
}

fn move_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // another drive: copy, then remove the original only once the copy is whole
    copy_whole(from, to)?;
    std::fs::remove_file(from).map_err(|e| {
        let _ = std::fs::remove_file(to);
        Error::Rule(format!(
            "The file couldn't be removed from {} ({e}). Use Copy in instead.",
            from.parent().unwrap_or(from).display()
        ))
    })
}

/// Copies under another name first, so a copy cut short never stands there as the file.
fn copy_whole(from: &Path, to: &Path) -> Result<()> {
    static N: AtomicU32 = AtomicU32::new(0);
    let part = to.with_file_name(format!(
        ".bagel-{}-{}.part",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::copy(from, &part)
        .and_then(|_| std::fs::rename(&part, to))
        .map_err(|e| {
            let _ = std::fs::remove_file(&part);
            Error::file(from, "copied", &e)
        })
}
