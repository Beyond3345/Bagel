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
/// The Bagel that made the last backup, written before it is copied so the backup carries it.
pub const BACKUP_VERSION: &str = "backup.version";
/// Automatic backups: `off`, `daily`, or weekly when unset.
pub const AUTO_BACKUP: &str = "backup.auto";
/// Why the last automatic backup failed; removed when one works.
pub const AUTO_BACKUP_ERROR: &str = "backup.auto_error";
/// Four letters or digits in the names of this data's automatic backups, so that two computers
/// sharing a backup folder never delete each other's.
pub const AUTO_BACKUP_TAG: &str = "backup.auto_tag";
/// "1" once the data file was rewritten without what had been deleted from it before Bagel
/// overwrote deleted data itself.
pub const COMPACTED: &str = "backup.compacted";
/// The folder the full CV was exported to last.
pub const CV_FOLDER: &str = "ui.cv_folder";
/// "1" while the sidebar is hidden on this computer.
pub const NO_SIDEBAR: &str = "ui.no_sidebar";
/// "1" once Today's line about backups on this disk was closed.
pub const BACKUP_LINE: &str = "ui.backup_line";
/// The folders answered "Skip" in the last import here, their paths one a line.
pub const IMPORT_SKIPPED: &str = "ui.import_skipped";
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
