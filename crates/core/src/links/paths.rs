//! Every stored path at once: a renamed folder, or another University folder.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use super::{base, is_absolute_anywhere, is_web, nfc, reindex, resolve, store_path, strip_base};
use crate::{Error, Result, settings};

/// Runs `f` as one step, undone when it or its commit fails; works inside a transaction too.
pub(crate) fn atomic<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let outermost = conn.is_autocommit();
    conn.execute_batch("SAVEPOINT bagel_step")?;
    let r = f().and_then(|v| {
        conn.execute_batch("RELEASE bagel_step")?;
        Ok(v)
    });
    if r.is_err() && !conn.is_autocommit() {
        // The outermost RELEASE is a commit, which another reader of the file can refuse. Left
        // open, everything saved later would be lost on quit. ROLLBACK needs no lock.
        conn.execute_batch(if outermost {
            "ROLLBACK"
        } else {
            "ROLLBACK TO bagel_step; RELEASE bagel_step"
        })
        .ok();
    }
    r
}

/// Everywhere a path is stored: table, key column, path column.
const PATHS: [(&str, &str, &str); 4] = [
    ("links", "id", "path"),
    ("link_local_paths", "link_id", "path"),
    ("library_items", "id", "file_path"),
    // a Library file's path on this device only (`library::own_file`): a setting per item
    ("settings", "CAST(substr(key, 15) AS INTEGER)", "value"),
];
pub(super) const LINKS: usize = 0;
pub(super) const ITEMS: usize = 2;
/// Which rows of the settings those are.
const OWN_FILES: &str = "key LIKE 'links.library.%'";

/// Every stored path as (index into `PATHS`, row, stored text). A web page's address is none.
pub(super) fn stored_paths(conn: &Connection) -> Result<Vec<(usize, i64, String)>> {
    let mut out: Vec<(usize, i64, String)> = Vec::new();
    for (i, (table, key, col)) in PATHS.iter().enumerate() {
        let only = if *table == "settings" { OWN_FILES } else { "1" };
        let mut st = conn.prepare(&format!(
            "SELECT {key}, {col} FROM {table} WHERE {col} IS NOT NULL AND {only}"
        ))?;
        let rows = st.query_map([], |r| Ok((i, r.get(0)?, r.get(1)?)))?;
        out.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    out.retain(|(.., stored)| !is_web(stored));
    Ok(out)
}

pub(super) fn write_path(conn: &Connection, table: usize, row: i64, stored: &str) -> Result<()> {
    let (name, key, col) = PATHS[table];
    if name == "settings" {
        return crate::library::set_own_file(conn, row, Some(stored));
    }
    conn.execute(
        &format!("UPDATE {name} SET {col} = ?2 WHERE {key} = ?1"),
        params![row, stored],
    )?;
    if name == "library_items" {
        Ok(())
    } else {
        reindex(conn, row)
    }
}

/// Folders that are now elsewhere, as (from, to), a parent before what was in it: every link and
/// Library file at or inside them follows. One that still opens where it is, and wouldn't at the
/// new place, stays.
pub(crate) fn repoint(conn: &Connection, moves: &[(PathBuf, PathBuf)]) -> Result<()> {
    for (table, row, stored) in stored_paths(conn)? {
        let old = resolve(conn, &stored)?;
        let mut new = old.clone();
        for (from, to) in moves {
            if let Some(rest) = strip_base(from, &new) {
                new.clone_from(to);
                new.extend(rest);
            }
        }
        if new != old && (new.exists() || !old.exists()) {
            write_path(conn, table, row, &store_path(conn, &new)?)?;
        }
    }
    Ok(())
}

/// How many links and Library files are stored relative to the University folder.
pub fn in_base(conn: &Connection) -> Result<usize> {
    let all = stored_paths(conn)?;
    Ok(all
        .iter()
        .filter(|(_, _, s)| !is_absolute_anywhere(s))
        .count())
}

/// Makes `new` the University folder. When it is the old one in a new place (`moved`), what was
/// linked inside follows it; when it is a different folder, links keep pointing into the old one:
/// with sync on, where a stored path is shared by every computer, by a path of this device's own.
/// What was linked with its full path and is in the new folder is stored relative to it.
pub fn set_base(conn: &Connection, new: &Path, moved: bool) -> Result<()> {
    let text = new.to_str().ok_or_else(|| {
        Error::Rule(
            "That folder's name has characters that aren't valid text. Choose another.".into(),
        )
    })?;
    let before = base(conn)?;
    let same = before
        .as_ref()
        .is_none_or(|old| strip_base(old, new).is_some_and(|rest| rest.is_empty()));
    let mut keep = Vec::new();
    if !moved && !same {
        for (table, row, stored) in stored_paths(conn)? {
            if !is_absolute_anywhere(&stored) {
                keep.push((table, row, resolve(conn, &stored)?));
            }
        }
    }
    atomic(conn, || {
        settings::set(conn, settings::BASE_FOLDER, Some(text))?;
        if let Some(old) = before.as_ref().filter(|_| moved && !same) {
            folders_follow(conn, old, new)?;
        }
        let synced = crate::sync::is_on(conn)?;
        for (table, row, path) in keep {
            if !synced {
                write_path(conn, table, row, &store_path(conn, &path)?)?;
            } else if table == ITEMS {
                if crate::library::own_file(conn, row)?.is_none() {
                    let own = nfc(&path.to_string_lossy());
                    crate::library::set_own_file(conn, row, Some(&own))?;
                }
            } else if table == LINKS {
                // a path this device already has of its own stays
                conn.execute(
                    "INSERT OR IGNORE INTO link_local_paths (link_id, path) VALUES (?1, ?2)",
                    params![row, nfc(&path.to_string_lossy())],
                )?;
            } else {
                // relative, and this device's own already
                write_path(conn, table, row, &nfc(&path.to_string_lossy()))?;
            }
        }
        let old = before.as_deref().filter(|_| moved && !same);
        super::repair::store_inside(conn, old.map(|old| (old, new)))
    })
}

/// The backup folder, the full CV's and the sync folder, when they were inside the University
/// folder that moved.
fn folders_follow(conn: &Connection, old: &Path, new: &Path) -> Result<()> {
    for key in [settings::BACKUP_FOLDER, settings::CV_FOLDER] {
        let inside = settings::get(conn, key)?.and_then(|f| {
            Some(new.join(strip_base(old, Path::new(&f))?.iter().collect::<PathBuf>()))
        });
        if let Some(there) = inside.filter(|p| p.is_dir()) {
            settings::set(conn, key, there.to_str())?;
        }
    }
    if let Some(rest) =
        crate::sync::state_folder(conn)?.and_then(|f| strip_base(old, Path::new(&f)))
    {
        let mut there = new.to_path_buf();
        there.extend(rest);
        // another sync folder, or none there: Settings › Sync says what is wrong
        let _ = crate::sync::move_to(conn, &there);
    }
    Ok(())
}

/// `path` with every `..` taken out as text, so a path that leaves a folder doesn't count as in it.
pub(super) fn without_parents(path: PathBuf) -> PathBuf {
    use std::path::Component as C;
    if !path.components().any(|c| c == C::ParentDir) {
        return path;
    }
    let mut out = PathBuf::new();
    for c in path.components() {
        match (c, out.components().next_back()) {
            (C::ParentDir, Some(C::Normal(_))) => {
                out.pop();
            }
            (C::ParentDir, Some(C::RootDir | C::Prefix(_))) => {}
            _ => out.push(c),
        }
    }
    out
}

/// Where `path` really is, without symbolic links and mapped drives, as far as it exists.
pub(crate) fn real(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| match (path.parent(), path.file_name()) {
            (Some(dir), Some(name)) => real(dir).join(name),
            _ => path.to_path_buf(),
        })
}

/// `path` as reached through `base`, when it is in there by another way (a symbolic link, a
/// mapped drive); else as it is.
pub(crate) fn through(base: &Path, path: &Path) -> PathBuf {
    let path = without_parents(path.to_path_buf());
    if strip_base(base, &path).is_some() {
        return path;
    }
    match strip_base(&real(base), &real(&path)) {
        Some(rest) => base.join(rest.iter().collect::<PathBuf>()),
        None => path,
    }
}
