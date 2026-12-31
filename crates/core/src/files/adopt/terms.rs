//! Which term, and which course, a found folder belongs to in Bagel.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::{FoundTerm, PlanTerm, same_name};
use crate::courses::{self, Term};
use crate::links;
use crate::{Error, Result, settings};

/// `Y2T1` → (2, 1); case and a space or dash between the parts are allowed, and after them a
/// year or a number: `Y1T1 2025-26`, `Y1T1 (2)`. Other words make it no term: `Y1T1 backup`.
pub fn term_name(name: &str) -> Option<(u32, u32)> {
    let apart = |c: char| matches!(c, ' ' | '-' | '_');
    let number = |s: &str| {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        (1..=2).contains(&n).then_some(n)
    };
    let rest = name.trim_start_matches(apart).strip_prefix(['Y', 'y'])?;
    let rest = rest.trim_start_matches(apart);
    let y = number(rest)?;
    let after = rest[y..]
        .trim_start_matches(apart)
        .strip_prefix(['T', 't'])?;
    let after = after.trim_start_matches(apart);
    let t = number(after)?;
    let plain = !after[t..].contains(char::is_alphabetic);
    plain.then(|| Some((rest[..y].parse().ok()?, after[..t].parse().ok()?)))?
}

/// `Y1T1 (2)`: a second folder for one place, which has names of its own.
pub(super) fn is_second(folder: &str) -> bool {
    folder
        .trim_end()
        .strip_suffix(')')
        .and_then(|f| f.rsplit_once('('))
        .is_some_and(|(_, n)| n.len() <= 2 && n.parse::<u8>().is_ok())
}

/// How a folder being imported stands to the University folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    /// It is the University folder, or there is none yet.
    Same,
    /// The University folder is gone, so this counts as its new place.
    Moved,
    /// The University folder is somewhere else and still there.
    Other,
}

pub fn root_is(conn: &Connection, root: &Path) -> Result<Root> {
    let base = settings::get(conn, settings::BASE_FOLDER)?.map(PathBuf::from);
    Ok(match base {
        None => Root::Same,
        Some(b) if links::strip_base(&b, root).is_some_and(|rest| rest.is_empty()) => Root::Same,
        Some(b) if !b.is_dir() => Root::Moved,
        Some(_) => Root::Other,
    })
}

/// Which term a planned one is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    /// The one with its folder, else its year and name, else a new one.
    #[default]
    Find,
    /// This one, which the user was shown.
    Is(i64),
    /// The one with its year and name, else a new one, whatever its folder says.
    Named,
}

fn with_folder(conn: &Connection, folder: &str) -> Result<Option<i64>> {
    let mut st = conn.prepare("SELECT id, folder FROM terms WHERE folder IS NOT NULL")?;
    let all: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(all
        .into_iter()
        .find(|(_, f)| same_name(f, folder))
        .map(|(id, _)| id))
}

/// The term Bagel has for a found folder: the one with that folder, else the one at that place in
/// that year, unless `named`: bagel-setup.txt says what it is called. Folder names and places say
/// nothing about another folder than the University folder: that can be another degree's.
pub fn known_term(
    conn: &Connection,
    root: &Path,
    ft: &FoundTerm,
    named: bool,
) -> Result<Option<Term>> {
    if root_is(conn, root)? == Root::Other {
        return Ok(None);
    }
    let all = courses::terms(conn)?;
    if let Some(id) = with_folder(conn, &ft.folder)? {
        return Ok(all.into_iter().find(|t| t.id == id));
    }
    if named || is_second(&ft.folder) {
        return Ok(None);
    }
    for t in all {
        let own: Option<String> =
            conn.query_row("SELECT folder FROM terms WHERE id = ?1", [t.id], |r| {
                r.get(0)
            })?;
        let free = own.is_none_or(|f| !crate::files::has_files(&root.join(f)));
        if free && crate::files::term_place(conn, t.id)? == (ft.year, ft.term) {
            return Ok(Some(t));
        }
    }
    Ok(None)
}

/// The term a planned one means, and whether Bagel had it.
pub(super) fn term_for(conn: &Connection, t: &PlanTerm, root: Root) -> Result<(i64, bool)> {
    let all = courses::terms(conn)?;
    let known = match t.term {
        // gone since it was shown: by its name
        Which::Is(id) => Some(id).filter(|id| all.iter().any(|t| t.id == *id)),
        Which::Find if root != Root::Other => with_folder(conn, &t.folder)?,
        _ => None,
    };
    let named = || {
        all.iter()
            .find(|e| {
                same_name(e.year.trim(), t.year.trim()) && same_name(e.name.trim(), t.name.trim())
            })
            .map(|e| e.id)
    };
    if let Some(id) = known.or_else(named) {
        return Ok((id, true));
    }
    let id = courses::add_term(conn, &t.year, &t.name, None, None)
        .map_err(|e| in_folder(&t.folder, e))?;
    Ok((id, false))
}

/// A refusal with the folder it is about.
pub(super) fn in_folder(folder: &str, e: Error) -> Error {
    match e {
        Error::Rule(why) => Error::Rule(format!("{folder}: {why}")),
        e => e,
    }
}

/// The folder each course was imported from without being organised: its first linked one that
/// stands where a course folder does. A code changed, or a course moved to another term, stays known.
pub(super) fn homes(conn: &Connection, root: &Path) -> Result<Vec<(i64, PathBuf)>> {
    let mut st = conn.prepare(
        "SELECT l.course_id, l.id FROM links l JOIN courses c ON c.id = l.course_id \
         WHERE l.kind = 'folder' AND c.term_id IS NOT NULL ORDER BY l.course_id, l.id",
    )?;
    let ids: Vec<(i64, i64)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out: Vec<(i64, PathBuf)> = Vec::new();
    for (course, link) in ids {
        if out.last().is_some_and(|(c, _)| *c == course) {
            continue;
        }
        let path = links::link(conn, link)?.path;
        if links::strip_base(root, &path).is_some_and(|rest| (1..=3).contains(&rest.len())) {
            out.push((course, path));
        }
    }
    Ok(out)
}

/// The course of this term whose folder is `folder`.
pub(super) fn course_with(conn: &Connection, term: i64, folder: &str) -> Result<Option<i64>> {
    let mut st =
        conn.prepare("SELECT id, folder FROM courses WHERE term_id = ?1 AND folder IS NOT NULL")?;
    let all: Vec<(i64, String)> = st
        .query_map([term], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(all
        .into_iter()
        .find(|(_, f)| same_name(f, folder))
        .map(|(id, _)| id))
}

/// Whether another term, or another course of the same term, has this folder.
fn taken(conn: &Connection, table: &str, id: i64, folder: &str) -> Result<bool> {
    let beside = if table == "courses" {
        "AND term_id = (SELECT term_id FROM courses WHERE id = ?1)"
    } else {
        ""
    };
    let sql = format!("SELECT folder FROM {table} WHERE id <> ?1 AND folder IS NOT NULL {beside}");
    let others = crate::files::names(conn, &sql, [id])?;
    Ok(others.iter().any(|o| same_name(o, folder)))
}

/// Lets go of a term's folder name `folder`, unless it is `keep`'s: a new one is chosen for it.
pub(super) fn clear_folder(conn: &Connection, folder: &str, keep: i64) -> Result<()> {
    let mut st =
        conn.prepare("SELECT id, folder FROM terms WHERE folder IS NOT NULL AND id <> ?1")?;
    let others: Vec<(i64, String)> = st
        .query_map([keep], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, f) in others {
        if same_name(&f, folder) {
            conn.execute("UPDATE terms SET folder = NULL WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

/// Records `found` as the folder of a term or course. A name Bagel had already chosen gives way
/// when nothing is in that folder, or it isn't there: the user's own folder is the real one.
/// Returns the replaced folder and the real one, for what was linked inside.
pub(super) fn adopt_folder(
    conn: &Connection,
    table: &str,
    id: i64,
    parent: &Path,
    found: &str,
    ours: bool,
) -> Result<Option<(PathBuf, PathBuf)>> {
    // a name says which folder in the University folder; another folder's is only linked
    if !ours || taken(conn, table, id, found)? {
        return Ok(None);
    }
    let stored: Option<String> = conn.query_row(
        &format!("SELECT folder FROM {table} WHERE id = ?1"),
        [id],
        |r| r.get(0),
    )?;
    let old = stored.as_ref().map(|s| parent.join(s));
    if let (Some(s), Some(old)) = (&stored, &old)
        && (same_name(s, found) || crate::files::has_files(old))
    {
        return Ok(None);
    }
    conn.execute(
        &format!("UPDATE {table} SET folder = ?2 WHERE id = ?1"),
        rusqlite::params![id, found],
    )?;
    Ok(old.map(|old| (old, parent.join(found))))
}
