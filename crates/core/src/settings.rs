//! App settings: one text value per key.

use rusqlite::{Connection, OptionalExtension, params};

use crate::Result;

/// The folder links are stored relative to (for example a `OneDrive` folder), so they still work on a
/// second computer.
pub const BASE_FOLDER: &str = "links.base_folder";
/// When the last backup was made, local time as `2026-12-07T21:30`.
pub const LAST_BACKUP: &str = "backup.last";
/// The folder the last backup went to.
pub const BACKUP_FOLDER: &str = "backup.folder";
/// "1" when Bagel organises the base folder into term and course folders.
pub const ORGANISE: &str = "files.organise";
/// The subfolders made in every course folder, as a JSON list of names.
pub const SUBFOLDERS: &str = "files.subfolders";

pub fn get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

/// Sets a value; `None` removes the key.
pub fn set(conn: &Connection, key: &str, value: Option<&str>) -> Result<()> {
    match value {
        Some(v) => conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, v],
        )?,
        None => conn.execute("DELETE FROM settings WHERE key = ?1", [key])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn set_replaces_and_none_removes() {
        let c = db::open_in_memory().unwrap();
        assert_eq!(get(&c, BASE_FOLDER).unwrap(), None);
        set(&c, BASE_FOLDER, Some("/Users/sample/OneDrive")).unwrap();
        set(&c, BASE_FOLDER, Some("/Users/sample/Dropbox")).unwrap();
        assert_eq!(
            get(&c, BASE_FOLDER).unwrap().as_deref(),
            Some("/Users/sample/Dropbox")
        );
        set(&c, BASE_FOLDER, None).unwrap();
        assert_eq!(get(&c, BASE_FOLDER).unwrap(), None);
    }
}
