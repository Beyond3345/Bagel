//! A course whose folder isn't where Bagel has it: renamed or moved outside Bagel, not brought by
//! the drive yet, or changed on two computers at once.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use super::clean::made_course_dir;
use super::{adopt, check_path, names, relocate, root, term_folder, unique};
use crate::links::{self, Fit, strip_base};
use crate::{Error, Result, courses, settings};

/// The codes of the courses whose folder isn't where Bagel has it, while the University folder is
/// there: moved or renamed since, as after restoring an older backup.
pub fn away(conn: &Connection) -> Result<Vec<String>> {
    let Some(root) = root(conn)?.filter(|r| r.is_dir()) else {
        return Ok(Vec::new());
    };
    let mut st = conn.prepare(
        "SELECT c.code, t.folder, c.folder FROM courses c JOIN terms t ON t.id = c.term_id
         WHERE c.folder IS NOT NULL AND t.folder IS NOT NULL ORDER BY c.code",
    )?;
    let all = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(String, String, String)>>>()?;
    Ok(all
        .into_iter()
        .filter(|(_, term, course)| !root.join(term).join(course).is_dir())
        .map(|(code, ..)| code)
        .collect())
}

/// Where a course's folder should be, when the University folder is there and it isn't.
pub fn gone(conn: &Connection, course_id: i64) -> Result<Option<PathBuf>> {
    if root(conn)?.is_none_or(|r| !r.is_dir()) {
        return Ok(None);
    }
    Ok(made_course_dir(conn, course_id)?.filter(|d| !d.is_dir()))
}

/// `COMP1080` of `COMP1080 (2)`, the name a folder gets when the plain one is taken.
pub fn plain_name(folder: &str) -> &str {
    folder
        .strip_suffix(')')
        .and_then(|f| f.rsplit_once(" ("))
        .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(folder, |(name, _)| name)
}

/// The folders of every course as Bagel has them, there or not.
fn course_dirs(conn: &Connection) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for id in super::ids(conn, "SELECT id FROM courses WHERE folder IS NOT NULL")? {
        out.extend(made_course_dir(conn, id)?);
    }
    Ok(out)
}

/// Folders in the term folders that no course has, for a course whose own is gone: those with
/// its code or its folder's name first. At most three.
pub fn stray_folders(conn: &Connection, course_id: i64) -> Result<Vec<PathBuf>> {
    let (Some(root), Some(old)) = (root(conn)?, made_course_dir(conn, course_id)?) else {
        return Ok(Vec::new());
    };
    let plain = |n: &str| courses::normalise_code(plain_name(n));
    let last = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let mine = [
        plain(&courses::course(conn, course_id)?.code),
        plain(&last(&old).unwrap_or_default()),
    ];
    let known = names(
        conn,
        "SELECT folder FROM terms WHERE folder IS NOT NULL",
        [],
    )?;
    let have = course_dirs(conn)?;
    let mut out = Vec::new();
    for term in adopt::dirs(&root) {
        let is_term = known
            .iter()
            .any(|k| k.to_lowercase() == term.to_lowercase())
            || adopt::term_name(&term).is_some();
        for name in is_term
            .then(|| adopt::dirs(&root.join(&term)))
            .into_iter()
            .flatten()
        {
            let dir = root.join(&term).join(&name);
            if !have.iter().any(|h| strip_base(h, &dir).is_some()) {
                let other_term = dir.parent() != old.parent();
                out.push((!mine.contains(&plain(&name)), other_term, dir));
            }
        }
    }
    out.sort();
    out.truncate(3);
    Ok(out.into_iter().map(|(.., dir)| dir).collect())
}

/// Makes `chosen` the folder of a course: as it is when it is in the folder of the course's term,
/// else moved there. What was linked in the folder Bagel had follows.
pub fn choose_folder(conn: &Connection, course_id: i64, chosen: &Path) -> Result<()> {
    relocate::reachable(conn)?;
    let Some(root) = root(conn)? else {
        return Err(Error::Rule(
            "Bagel isn't organising a University folder. Turn it on in Settings › Files.".into(),
        ));
    };
    let chosen = links::through(&root, chosen);
    if !chosen.is_dir() || strip_base(&root, &chosen).is_none_or(|rest| rest.is_empty()) {
        return Err(Error::Rule(format!(
            "Choose a folder inside the University folder, {}.",
            root.display()
        )));
    }
    let (term, _) = super::course_folder(conn, course_id)?;
    let old = made_course_dir(conn, course_id)?;
    let mut others = course_dirs(conn)?;
    for t in names(
        conn,
        "SELECT folder FROM terms WHERE folder IS NOT NULL",
        [],
    )? {
        // stands for whatever is in it: neither the term's folder nor one around it will do
        others.push(root.join(&t).join("-"));
    }
    let used = |d: &PathBuf| {
        Some(d) != old.as_ref()
            && (strip_base(&chosen, d).is_some() || strip_base(d, &chosen).is_some())
    };
    if others.iter().any(used) {
        return Err(Error::Rule(format!(
            "{} is a term's folder, or another course has it. Choose the folder of this course.",
            chosen.display()
        )));
    }
    let parent = root.join(term_folder(conn, term)?);
    let save = |name: &str| -> Result<()> {
        conn.execute(
            "UPDATE courses SET folder = ?2 WHERE id = ?1",
            params![course_id, name],
        )?;
        let moves: Vec<_> = old
            .iter()
            .map(|old| (old.clone(), parent.join(name)))
            .collect();
        links::repoint(conn, &moves)
    };
    if let Some([name]) = strip_base(&parent, &chosen).as_deref() {
        links::atomic(conn, || save(name))?;
    } else {
        std::fs::create_dir_all(&parent)?;
        let name = chosen
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let name = unique(&name, &adopt::dirs(&parent));
        let to = parent.join(&name);
        check_path(&to)?;
        relocate::relocate(conn, &chosen, &to, || save(&name))?;
    }
    // links another computer made meanwhile, with a name neither folder has
    links::follow_courses(conn).map(drop)
}

/// After joining with none chosen yet: the University folder, when the sync folder is in it.
/// Only recorded, as the folders are the other computers' already.
pub(crate) fn found_in(conn: &Connection, folder: &Path) -> Result<()> {
    if settings::get(conn, settings::BASE_FOLDER)?.is_some() {
        return Ok(());
    }
    let terms = names(
        conn,
        "SELECT folder FROM terms WHERE folder IS NOT NULL",
        [],
    )?;
    if !terms.is_empty() && links::fit(conn, folder)? == Fit::Yes {
        super::use_folder(conn, folder)?;
    }
    Ok(())
}

/// Joined, with links into a University folder that hasn't been chosen on this computer.
pub fn unknown(conn: &Connection) -> Result<bool> {
    Ok(settings::get(conn, settings::BASE_FOLDER)?.is_none() && links::in_base(conn)? > 0)
}

#[cfg(test)]
mod tests;
