//! Deleting in Bagel clears the organised folder too (owner, 9 December 2026): a removed course
//! or empty term takes its folder to the Trash, and a removed link or Library item takes its file
//! when that file sits inside a course folder. Always the system Trash / Recycle Bin, so a
//! mistake can be undone there; never anything outside the organised course folders.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};

use super::root;
use crate::{Error, Result, courses, library, links};

/// Whether `path` is inside one of the organised course folders (`<root>/<term>/<course>/…`).
pub fn in_course_folder(conn: &Connection, path: &Path) -> Result<bool> {
    let Some(root) = root(conn)? else {
        return Ok(false);
    };
    Ok(links::strip_base(&root, path).is_some_and(|rest| rest.len() >= 3))
}

fn trash(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    trash::delete(path).map_err(|e| {
        Error::Rule(format!(
            "Removed in Bagel, but {} couldn't be moved to the Trash ({e}). Delete it yourself if you no longer need it.",
            path.display()
        ))
    })
}

/// The course's folder as already made (no name is chosen for a course that never had one).
fn made_course_dir(conn: &Connection, id: i64) -> Result<Option<PathBuf>> {
    let Some(root) = root(conn)? else {
        return Ok(None);
    };
    let names: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT t.folder, c.folder FROM courses c JOIN terms t ON t.id = c.term_id WHERE c.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match names {
        Some((Some(t), Some(c))) => Some(root.join(t).join(c)),
        _ => None,
    })
}

/// Removes a course or project (see `courses::remove_course`) and moves a course's organised
/// folder to the Trash.
pub fn remove_course(conn: &Connection, id: i64, with_assessments: bool) -> Result<()> {
    let dir = made_course_dir(conn, id)?;
    courses::remove_course(conn, id, with_assessments)?;
    dir.map_or(Ok(()), |d| trash(&d))
}

/// Removes a term (refused while it has courses) and moves its folder to the Trash when no file
/// is left in it (empty subfolders don't count).
pub fn remove_term(conn: &Connection, id: i64) -> Result<()> {
    let folder: Option<String> = conn
        .query_row("SELECT folder FROM terms WHERE id = ?1", [id], |r| r.get(0))
        .optional()?
        .flatten();
    let dir = root(conn)?.zip(folder).map(|(r, f)| r.join(f));
    courses::remove_term(conn, id)?;
    match dir {
        Some(d) if !has_files(&d) => trash(&d),
        _ => Ok(()),
    }
}

pub(super) fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let p = e.path();
            if p.is_dir() {
                has_files(&p)
            } else {
                // Finder's and Explorer's own leftovers don't count as the user's files
                !matches!(
                    e.file_name().to_str(),
                    Some(".DS_Store" | "desktop.ini" | "Thumbs.db")
                )
            }
        })
    })
}

/// Whether removing this link also moves its file to the Trash, for the button's wording.
pub fn link_takes_file(conn: &Connection, link: &links::Link) -> bool {
    link.kind == "file"
        && link.path.is_file()
        && in_course_folder(conn, &link.path).unwrap_or(false)
}

/// Removes a link; a file inside a course folder goes to the Trash with it.
pub fn remove_link(conn: &Connection, id: i64) -> Result<()> {
    let l = links::link(conn, id)?;
    let takes = link_takes_file(conn, &l);
    links::remove_link(conn, id)?;
    if takes { trash(&l.path) } else { Ok(()) }
}

/// Deletes a Library item (refused while a `.bib` still has it); its file goes to the Trash when it
/// sits inside a course folder.
pub fn remove_item(conn: &Connection, id: i64) -> Result<()> {
    let file = library::item(conn, id)?.file;
    library::remove_item(conn, id)?;
    match file {
        Some(f) if f.is_file() && in_course_folder(conn, &f)? => trash(&f),
        _ => Ok(()),
    }
}
