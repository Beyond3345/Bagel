//! Paths that are the same place written another way, and stored ones put right after a change
//! made on another computer or before the University folder was chosen.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::paths::{ITEMS, LINKS, stored_paths, without_parents, write_path};
use super::{base, exists, is_absolute_anywhere, nfc, real, resolve_in, store_path, strip_base};
use crate::Result;

/// Whether `path` is `dir` or in it, also when one is reached another way (a symbolic link, a
/// mapped drive, other capitals).
pub fn inside(dir: &Path, path: &Path) -> bool {
    strip_base(dir, path).is_some() || strip_base(&real(dir), &real(path)).is_some()
}

/// Whether both are the one file or folder.
pub fn same_place(a: &Path, b: &Path) -> bool {
    inside(a, b) && inside(b, a)
}

/// `path` as the disk spells it. Stored names are NFC, a Mac may have written the other form, and
/// Windows and Linux take the two for different names. macOS finds either.
pub(super) fn as_on_disk(path: PathBuf) -> PathBuf {
    if cfg!(target_os = "macos") || path.to_string_lossy().is_ascii() || path.exists() {
        return path;
    }
    respell(&path, |dir| {
        let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .filter_map(|e| e.file_name().into_string().ok())
            .collect()
    })
}

/// `path` with each name as `list` has it in its folder, when only the NFC form is the same.
fn respell(path: &Path, list: impl Fn(&Path) -> Vec<String>) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        let name = part.as_os_str().to_string_lossy();
        let there = (!name.is_ascii())
            .then(|| list(&out))
            .filter(|all| !all.iter().any(|n| *n == name))
            .and_then(|all| all.into_iter().find(|n| nfc(n) == nfc(&name)));
        match there {
            Some(n) => out.push(n),
            None => out.push(part),
        }
    }
    out
}

/// Stores again what is stored with its full path but is in the University folder: linked before
/// that was chosen, or while another one was. With `moved`, the old one and the new, what still
/// has the old one's full path follows first. A path of this device's own that says the same as
/// the shared one goes.
pub(super) fn store_inside(conn: &Connection, moved: Option<(&Path, &Path)>) -> Result<()> {
    for (table, row, stored) in stored_paths(conn)? {
        if !is_absolute_anywhere(&stored) {
            continue;
        }
        let old = without_parents(PathBuf::from(&stored));
        let new = moved
            .and_then(|(from, to)| {
                let rest = strip_base(from, &old)?;
                Some(to.join(rest.iter().collect::<PathBuf>()))
            })
            .filter(|new| new.exists() || !old.exists())
            .unwrap_or(old);
        let again = store_path(conn, &new)?;
        if again != stored && !is_absolute_anywhere(&again) {
            write_path(conn, table, row, &again)?;
        }
    }
    conn.execute_batch(
        "DELETE FROM link_local_paths
           WHERE path = (SELECT l.path FROM links l WHERE l.id = link_id);
         DELETE FROM settings WHERE EXISTS (SELECT 1 FROM library_items i
           WHERE settings.key = 'links.library.' || i.id AND settings.value = i.file_path);",
    )?;
    Ok(())
}

/// How a folder fits what is stored relative to the University folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Some of it is there, or nothing is known yet.
    Yes,
    /// It is in this folder, one level up or down.
    Instead(PathBuf),
    No,
}

/// Whether `folder` is the University folder that links, Library files and term folders are in:
/// on another computer it is easily chosen one level too high or too low.
pub fn fit(conn: &Connection, folder: &Path) -> Result<Fit> {
    let mut first: BTreeSet<String> = stored_paths(conn)?
        .into_iter()
        .filter(|(.., s)| !is_absolute_anywhere(s))
        .filter_map(|(.., s)| s.split('/').next().map(str::to_owned))
        .collect();
    let mut st = conn.prepare("SELECT folder FROM terms WHERE folder IS NOT NULL")?;
    for f in st.query_map([], |r| r.get(0))? {
        first.insert(f?);
    }
    first.remove("");
    let holds = |dir: &Path| first.iter().any(|n| resolve_in(dir, n).exists());
    if first.is_empty() || holds(folder) {
        return Ok(Fit::Yes);
    }
    let below = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let near = folder
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(below.map(|e| e.path()).filter(|p| p.is_dir()));
    Ok(near
        .into_iter()
        .find(|d| holds(d))
        .map_or(Fit::No, Fit::Instead))
}

/// Whether it is a Library file, the row, whose list it is on, its course, the path and the kind.
type Stored = (bool, i64, String, i64, String, String);

/// A course, and its term's and its own folder.
pub(crate) type Home = (i64, String, String);

pub(crate) fn homes(conn: &Connection) -> Result<Vec<Home>> {
    let mut st = conn.prepare(
        "SELECT c.id, t.folder, c.folder FROM courses c JOIN terms t ON t.id = c.term_id
          WHERE t.folder IS NOT NULL AND c.folder IS NOT NULL",
    )?;
    Ok(st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A link or Library file added on one computer while another renamed or moved its course has the
/// folder's old name. One that isn't there but is at the same place in the folder its course has
/// today is pointed at that. Returns how many.
pub fn follow_courses(conn: &Connection) -> Result<usize> {
    follow_since(conn, &[])
}

/// `follow_courses`, also for what is in the folder its course had before (`was`), when another
/// course has that folder today.
pub(crate) fn follow_since(conn: &Connection, was: &[Home]) -> Result<usize> {
    let Some(root) = base(conn)? else {
        return Ok(0);
    };
    let homes = homes(conn)?;
    let mut st = conn.prepare(
        "SELECT 0, l.id, coalesce('c' || l.course_id, 'a' || l.assessment_id),
                coalesce(l.course_id, a.course_id), l.path, l.kind
           FROM links l LEFT JOIN assessments a ON a.id = l.assessment_id
          WHERE coalesce(l.course_id, a.course_id) IS NOT NULL
         UNION ALL
         SELECT 1, i.id, '', coalesce(u.course_id, a.course_id), i.file_path, 'file'
           FROM library_items i JOIN library_uses u ON u.item_id = i.id
           LEFT JOIN assessments a ON a.id = u.assessment_id
          WHERE i.file_path IS NOT NULL AND coalesce(u.course_id, a.course_id) IS NOT NULL",
    )?;
    let mut all: Vec<Stored> = st
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let same = |a: &str, b: &str| nfc(a).to_lowercase() == nfc(b).to_lowercase();
    let mut n = 0;
    for i in 0..all.len() {
        let (item, id, list, course, path, kind) = all[i].clone();
        let mut parts = path.splitn(3, '/');
        let (false, Some(t), Some(c)) = (is_absolute_anywhere(&path), parts.next(), parts.next())
        else {
            continue;
        };
        // a folder that is some course's today is meant as it is
        let is = |h: &Home| same(&h.1, t) && same(&h.2, c);
        if homes.iter().any(is) && !was.iter().any(|h| h.0 == course && is(h)) {
            continue;
        }
        let Some(home) = homes.iter().find(|h| h.0 == course) else {
            continue;
        };
        let rest = parts.next().map_or_default(|r| format!("/{r}"));
        let new = format!("{}/{}{rest}", home.1, home.2);
        let taken = !item && all.iter().any(|o| o.2 == list && same(&o.4, &new));
        if taken
            || exists(&kind, &resolve_in(&root, &path))
            || !exists(&kind, &resolve_in(&root, &new))
        {
            continue;
        }
        write_path(conn, if item { ITEMS } else { LINKS }, id, &new)?;
        // a Library file used by two courses is listed twice
        for o in all.iter_mut().filter(|o| (o.0, o.1) == (item, id)) {
            o.4.clone_from(&new);
        }
        n += 1;
    }

    Ok(n)
}

#[cfg(test)]
mod tests;
