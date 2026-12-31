//! An item's file. Its path is the same on every computer when it is in the University folder;
//! with sync on, one elsewhere is kept as this device's own, or pointing to it here would break
//! it on the others.

use std::collections::HashMap;
use std::path::PathBuf;

use rusqlite::{Connection, OptionalExtension as _};

use crate::{Result, links, settings};

fn key(id: i64) -> String {
    format!("links.library.{id}")
}

/// Where the item's file is on this device, as it is stored, when that is another place than on
/// the others.
pub(crate) fn own_file(conn: &Connection, id: i64) -> Result<Option<String>> {
    settings::get(conn, &key(id))
}

pub(crate) fn set_own_file(conn: &Connection, id: i64, stored: Option<&str>) -> Result<()> {
    settings::set(conn, &key(id), stored)
}

/// Every one of those.
pub(super) fn own_files(conn: &Connection) -> Result<HashMap<i64, String>> {
    let mut st = conn.prepare(
        "SELECT CAST(substr(key, 15) AS INTEGER), value FROM settings
          WHERE key LIKE 'links.library.%' AND value IS NOT NULL",
    )?;
    Ok(st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The file an item has now: the shared path, this device's own, and where that opens.
pub(super) struct Kept {
    shared: String,
    own: Option<String>,
    pub(super) path: PathBuf,
}

pub(super) fn kept(conn: &Connection, id: i64) -> Result<Option<Kept>> {
    let shared: Option<String> = conn
        .query_row(
            "SELECT file_path FROM library_items WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let Some(shared) = shared else {
        return Ok(None);
    };
    let own = own_file(conn, id)?;
    let path = links::place(conn, "file", &shared, own.as_deref())?;
    Ok(Some(Kept { shared, own, path }))
}

/// The shared path and this device's own to save for `file`, chosen in place of `kept`.
pub(super) fn to_store(
    conn: &Connection,
    file: Option<&PathBuf>,
    kept: Option<Kept>,
) -> Result<(Option<String>, Option<String>)> {
    let Some(file) = file else {
        return Ok((None, None));
    };
    match kept {
        Some(k) if k.path == *file => Ok((Some(k.shared), k.own)),
        kept => {
            let new = links::store_path(conn, file)?;
            Ok(match kept {
                Some(k) if links::is_absolute_anywhere(&new) && crate::sync::is_on(conn)? => {
                    (Some(k.shared), Some(new))
                }
                _ => (Some(new), None),
            })
        }
    }
}
