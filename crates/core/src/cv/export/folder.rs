//! Where an export goes: a folder of its own per application, so one letter never carries another
//! company's text.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{DATA_LATEX, DATA_TYPST};
use crate::cv::{application_folder, applications};
use crate::{Error, Result};

/// A folder name from a title: `faculty-of-engineering-scholarship-2027`. Never empty (that would
/// be the parent folder), and short enough for every file system in any script.
fn slug(words: &str, fallback: &str) -> String {
    let name = words
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let name: String = name.chars().take(60).collect();
    match name.trim_end_matches('-') {
        "" => fallback.to_owned(),
        n => n.to_owned(),
    }
}

/// The application that `folder` is linked to, other than `me`.
fn taken_by(conn: &Connection, me: Option<i64>, folder: &Path) -> Result<Option<String>> {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let folder = real(folder);
    for a in applications(conn)? {
        if Some(a.id) != me && application_folder(conn, a.id)?.is_some_and(|f| real(&f) == folder) {
            return Ok(Some(a.title));
        }
    }
    Ok(None)
}

/// Where to export: the application's linked folder, unless not even the folder it was in is on
/// this computer; else a new one in `parent` named after its title and organisation, with a
/// number when that name is taken. The full CV (`None`) goes to
/// `full-cv`, and to the same folder next time.
pub fn suggest_folder(
    conn: &Connection,
    application: Option<i64>,
    parent: &Path,
) -> Result<PathBuf> {
    if let Some(id) = application
        && let Some(f) = application_folder(conn, id)?
        // on another computer the folder may be in a place that isn't here
        && (f.is_dir() || f.parent().is_some_and(Path::is_dir))
    {
        return Ok(f);
    }
    free_folder(conn, application, parent, false)
}

/// The folder to export to when the user picked `chosen`. One that holds other things gets a new
/// folder inside it: the export would lie loose among them, and a `cv.tex` there would win.
pub fn new_folder(conn: &Connection, application: Option<i64>, chosen: &Path) -> Result<PathBuf> {
    let exported = [DATA_LATEX, DATA_TYPST]
        .iter()
        .any(|d| chosen.join(d).exists());
    let hidden = |n: &std::ffi::OsStr| {
        // the system's own notes about a folder
        n.to_string_lossy().starts_with('.') || n.eq_ignore_ascii_case("desktop.ini")
    };
    let used = std::fs::read_dir(chosen)
        .is_ok_and(|list| list.flatten().any(|item| !hidden(&item.file_name())));
    if used && !exported {
        free_folder(conn, application, chosen, false)
    } else {
        Ok(chosen.to_path_buf())
    }
}

/// A new folder beside an exported one, to start again with another style.
pub fn folder_beside(
    conn: &Connection,
    application: Option<i64>,
    exported: &Path,
) -> Result<PathBuf> {
    free_folder(
        conn,
        application,
        exported.parent().unwrap_or(exported),
        true,
    )
}

/// A folder in `parent` that is free, or holds the full CV already unless it must be `new`.
fn free_folder(
    conn: &Connection,
    application: Option<i64>,
    parent: &Path,
    new: bool,
) -> Result<PathBuf> {
    let name = match application {
        Some(id) => {
            let a = super::applications::application(conn, id)?;
            let words = format!("{} {}", a.title, a.organisation.unwrap_or_default());
            slug(&words, "application")
        }
        None => "full-cv".to_owned(),
    };
    let first = parent.join(&name);
    let usable = |f: &Path| {
        let ours = !new
            && application.is_none()
            && (f.join(DATA_LATEX).exists() || f.join(DATA_TYPST).exists());
        // linked but missing here still counts as taken: it may be on another computer
        (ours || !f.exists()) && matches!(taken_by(conn, application, f), Ok(None))
    };
    Ok(std::iter::once(first)
        .chain((2..1000).map(|n| parent.join(format!("{name}-{n}"))))
        .find(|f| usable(f))
        .unwrap_or_else(|| parent.join(format!("{name}-{}", crate::db::new_id()))))
}

/// Refuses a folder that belongs to another application: its letter would be used for this one.
/// Two applications already linked to one folder (before this check) go on as they were.
pub(super) fn refuse_taken(
    conn: &Connection,
    application: Option<i64>,
    folder: &Path,
) -> Result<()> {
    if let Some(id) = application
        && application_folder(conn, id)?.is_some_and(|f| f == folder)
    {
        return Ok(());
    }
    match taken_by(conn, application, folder)? {
        Some(title) => Err(Error::Rule(format!(
            "This folder belongs to your application \"{title}\", with its cover letter. Choose \
             another folder."
        ))),
        None => Ok(()),
    }
}
