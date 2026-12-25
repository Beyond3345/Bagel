//! Deleting in Bagel clears the organised folder too (owner, 9 December 2026): a removed course
//! or empty term takes its folder to the Trash, and a removed link or Library item takes its file
//! when that file sits inside a course folder. Always the system Trash / Recycle Bin, so a
//! mistake can be undone there; never anything outside the organised course folders, and never a
//! file or folder something else in Bagel still uses. When the Trash refuses, nothing is removed.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};

use super::{Folder, root};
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
    to_trash(path).map_err(|e| {
        Error::Rule(format!(
            "{} couldn't be moved to the Trash ({e}). Nothing was removed. Close it if it is open in another app, then try again.",
            path.display()
        ))
    })
}

#[cfg(not(test))]
fn to_trash(path: &Path) -> std::result::Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

/// Tests never touch the real Trash: the file is deleted, or refused beside a `no-trash` file.
#[cfg(test)]
fn to_trash(path: &Path) -> std::result::Result<(), String> {
    if path.with_file_name("no-trash").exists() {
        return Err("refused".into());
    }
    if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
    .map_err(|e| e.to_string())
}

/// Every link and Library file except the one being removed: the course it belongs to (if any)
/// and where it is. A link with a path of its own here counts at both places: other computers
/// open the shared one, and so does this one when its own is gone.
fn others(
    conn: &Connection,
    link: Option<i64>,
    item: Option<i64>,
) -> Result<Vec<(Option<i64>, PathBuf)>> {
    let mut st = conn.prepare(
        "SELECT coalesce(l.course_id, a.course_id), p.path
           FROM (SELECT id, path FROM links UNION ALL SELECT link_id, path FROM link_local_paths) p
           JOIN links l ON l.id = p.id
           LEFT JOIN assessments a ON a.id = l.assessment_id
         WHERE l.id IS NOT ?1
         UNION ALL
         SELECT NULL, file_path FROM library_items WHERE file_path IS NOT NULL AND id IS NOT ?2",
    )?;
    let rows: Vec<(Option<i64>, String)> = st
        .query_map(params![link, item], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(course, stored)| Ok((course, links::resolve(conn, &stored)?)))
        .collect()
}

/// Whether one of `others` is this file, or a linked folder it sits in.
fn used(others: &[(Option<i64>, PathBuf)], file: &Path) -> bool {
    others
        .iter()
        .any(|(_, p)| links::strip_base(p, file).is_some())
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

/// Whether another term or course has the same folder, as when one was added on two computers.
pub fn folder_shared(conn: &Connection, which: Folder) -> Result<bool> {
    match which {
        Folder::Term(id) => {
            let list = "SELECT folder FROM terms WHERE folder IS NOT NULL AND id";
            let mine = super::names(conn, &format!("{list} = ?1"), [id])?;
            let rest = super::names(conn, &format!("{list} <> ?1"), [id])?;
            Ok(mine
                .iter()
                .any(|m| rest.iter().any(|r| r.to_lowercase() == m.to_lowercase())))
        }
        Folder::Course(id) => {
            let Some(dir) = made_course_dir(conn, id)? else {
                return Ok(false);
            };
            for other in super::ids(conn, "SELECT id FROM courses WHERE term_id IS NOT NULL")? {
                if other != id
                    && made_course_dir(conn, other)?
                        .is_some_and(|d| links::strip_base(&dir, &d).is_some())
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
}

/// Why a course's folder must stay when the course goes: another course has the same folder, or
/// something outside the course links into it.
fn folder_in_use(conn: &Connection, id: i64, dir: &Path) -> Result<bool> {
    if folder_shared(conn, Folder::Course(id))? {
        return Ok(true);
    }
    Ok(others(conn, None, None)?
        .iter()
        .any(|(course, p)| *course != Some(id) && links::strip_base(dir, p).is_some()))
}

/// Removes a course or project (see `courses::remove_course`) and moves a course's organised
/// folder to the Trash. Returns a note when the folder was kept because something else uses it.
pub fn remove_course(conn: &Connection, id: i64, with_assessments: bool) -> Result<Option<String>> {
    let dir = made_course_dir(conn, id)?.filter(|d| d.exists());
    // refused by courses::remove_course below: the folder must not go first
    let refused = !with_assessments && courses::assessment_count(conn, id)? > 0;
    let mut note = None;
    let mut gone = None;
    if let Some(d) = dir.filter(|_| !refused) {
        if folder_in_use(conn, id, &d)? {
            note = Some(format!(
                "Removed. Its folder {} stays, because something else in Bagel uses it.",
                d.display()
            ));
        } else {
            trash(&d)?;
            gone = Some(d);
        }
    }
    match (courses::remove_course(conn, id, with_assessments), gone) {
        (Ok(()), _) => Ok(note),
        (Err(e), Some(d)) => Err(Error::Rule(format!(
            "The folder {} is in the Trash, but the course is still in Bagel ({e}). Try again, or put the folder back from the Trash.",
            d.display()
        ))),
        (Err(e), None) => Err(e),
    }
}

/// Removes a term (refused while it has courses) and moves its folder to the Trash when no file
/// is left in it (empty subfolders don't count) and no other term has the same one.
pub fn remove_term(conn: &Connection, id: i64) -> Result<()> {
    let folder: Option<String> = conn
        .query_row(
            "SELECT folder FROM terms t WHERE id = ?1
               AND NOT EXISTS (SELECT 1 FROM terms o WHERE o.id <> t.id AND o.folder = t.folder)",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let dir = root(conn)?.zip(folder).map(|(r, f)| r.join(f));
    links::atomic(conn, || {
        courses::remove_term(conn, id)?;
        match dir {
            Some(d) if !has_files(&d) => trash(&d),
            _ => Ok(()),
        }
    })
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

/// Whether removing this link can also move its file to the Trash, for the button's wording: a
/// file in a course folder that no other link, linked folder or Library item uses.
pub fn link_takes_file(conn: &Connection, link: &links::Link) -> bool {
    link.kind == "file"
        && link.path.is_file()
        && in_course_folder(conn, &link.path).unwrap_or(false)
        && others(conn, Some(link.id), None).is_ok_and(|o| !used(&o, &link.path))
}

/// Removes a link. With `with_file`, a file only this link uses in a course folder goes to the
/// Trash with it.
pub fn remove_link(conn: &Connection, id: i64, with_file: bool) -> Result<()> {
    let l = links::link(conn, id)?;
    let takes = with_file && link_takes_file(conn, &l);
    links::atomic(conn, || {
        links::remove_link(conn, id)?;
        if takes { trash(&l.path) } else { Ok(()) }
    })
}

/// Deletes a Library item (refused while a `.bib` still has it); its file goes to the Trash when it
/// sits inside a course folder and no link or other item uses it.
pub fn remove_item(conn: &Connection, id: i64) -> Result<()> {
    let file = library::item(conn, id)?.file;
    links::atomic(conn, || {
        library::remove_item(conn, id)?;
        match file {
            Some(f)
                if f.is_file()
                    && in_course_folder(conn, &f)?
                    && !used(&others(conn, None, Some(id))?, &f) =>
            {
                trash(&f)
            }
            _ => Ok(()),
        }
    })
}
