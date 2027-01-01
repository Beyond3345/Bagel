//! Putting one file into a course's folder, and taking that back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use rusqlite::Connection;

use super::{adopt, check_path, course_dir, ensure_course, folder_name, subfolders};
use crate::{Error, Result, links};

/// A file on its way into a course's folder. From another drive, or kept online only, it can take a
/// while, so `carry` needs no database and can run off the UI thread.
#[derive(Clone)]
pub struct Placing {
    /// As it was given: `undo_place` must see that nothing was copied or moved.
    given: PathBuf,
    file: PathBuf,
    dir: PathBuf,
    /// Linked there, but not on the disk: another computer's files may be on their way.
    awaited: Vec<PathBuf>,
    move_it: bool,
}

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
    let placing = placing(conn, file, course_id, sub, move_it)?;
    let dest = placing.carry()?;
    placing.keep(conn, &dest)?;
    Ok(dest)
}

/// Where a file can go in a course's folder: the subfolders from Settings, each as the course has it
/// (`Lecture Notes` for Lectures), then the others that are there.
pub fn course_subfolders(conn: &Connection, course_id: i64) -> Result<Vec<String>> {
    let set = subfolders(conn)?;
    let Some(dir) = course_dir(conn, course_id)? else {
        return Ok(set);
    };
    let there = adopt::dirs(&dir);
    let mut out: Vec<String> = Vec::new();
    for name in set {
        let same = there.iter().find(|d| adopt::same_name(d, &name));
        let alike = || {
            let tag = adopt::tag_for(&name)?;
            there.iter().find(|d| adopt::tag_for(d) == Some(tag))
        };
        let name = same.or_else(alike).cloned().unwrap_or(name);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    let more: Vec<String> = there.into_iter().filter(|d| !out.contains(d)).collect();
    out.extend(more);
    Ok(out)
}

/// The first of `place`'s three steps: `carry` and `keep` follow.
pub fn placing(
    conn: &Connection,
    file: &Path,
    course_id: i64,
    sub: &str,
    move_it: bool,
) -> Result<Placing> {
    if file.is_dir() {
        return Err(Error::Rule(format!(
            "{} is really a folder, so Bagel can't copy or move it. Move it into the course folder in your file manager, then link it there.",
            file.file_name().unwrap_or_default().to_string_lossy()
        )));
    }
    let Some(dir) = ensure_course(conn, course_id)? else {
        return Err(Error::Rule(
            "Bagel isn't organising a University folder. Turn it on in Settings › Files.".into(),
        ));
    };
    // one that is there keeps its name, whatever Bagel would call it
    let dir = if dir.join(sub).is_dir() {
        dir.join(sub)
    } else {
        dir.join(folder_name(sub))
    };
    Ok(Placing {
        given: file.to_path_buf(),
        file: links::base(conn)?.map_or_else(|| file.to_path_buf(), |b| links::through(&b, file)),
        awaited: super::uses(conn)?.missing_in(&dir),
        dir,
        move_it,
    })
}

impl Placing {
    /// Copies or moves the file. Returns where it now is.
    pub fn carry(&self) -> Result<PathBuf> {
        // one at a time: two files with one name must not both find it free
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let (file, dir) = (&self.file, &self.dir);
        std::fs::create_dir_all(dir).map_err(|e| Error::file(dir, "made", &e))?;
        if file.parent().is_some_and(|p| links::same_place(dir, p)) {
            return Ok(self.given.clone());
        }
        let name = file
            .file_name()
            .ok_or_else(|| Error::Rule("Choose a file, not a folder.".into()))?
            .to_string_lossy();
        // spelled as it will be stored, so every computer finds it
        let name = links::nfc(&name);
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name.as_str(), ""),
        };
        let awaited = |p: &Path| {
            let same = |a: &PathBuf| links::strip_base(a, p).is_some_and(|rest| rest.is_empty());
            self.awaited.iter().any(same)
        };
        let dest = (1..10_000)
            .map(|i| {
                dir.join(if i == 1 {
                    name.clone()
                } else {
                    format!("{stem} ({i}){ext}")
                })
            })
            .find(|p| !p.exists() && !awaited(p))
            .unwrap_or_default();
        check_path(&dest)?;
        if self.move_it {
            move_file(file, &dest)?;
        } else {
            copy_whole(file, &dest)?;
        }
        Ok(dest)
    }

    /// Links to a moved file follow it; when they can't, it goes back.
    pub fn keep(&self, conn: &Connection, dest: &Path) -> Result<()> {
        if !self.move_it || dest == self.given {
            return Ok(());
        }
        // a link may be stored either way
        let moved = [
            (self.file.clone(), dest.to_path_buf()),
            (self.given.clone(), dest.to_path_buf()),
        ];
        links::atomic(conn, || links::repoint(conn, &moved))
            .map_err(|e| undo_place(conn, e, &self.file, dest, true))
    }

    /// `undo_place` for this one: `keep` is done, but saving the rest failed.
    pub fn undo(&self, conn: &Connection, e: Error, dest: &Path) -> Error {
        undo_place(conn, e, &self.given, dest, self.move_it)
    }

    /// Takes back a `carry` that `keep` never followed.
    pub fn put_back(&self, dest: &Path) -> Result<()> {
        if dest == self.given {
            return Ok(());
        }
        if !self.move_it {
            return Ok(std::fs::remove_file(dest)?);
        }
        if self.file.exists() {
            // another has its name since
            return Err(Error::Rule(format!(
                "The file is now at {}.",
                dest.display()
            )));
        }
        move_file(dest, &self.file)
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
