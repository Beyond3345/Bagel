//! The same choice made on two computers before they synced, which no name shows as a clash.

use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Map, Value as Json};

use crate::{Result, library};

/// The newest row kept for Restore, to tell what goes after it.
pub(super) fn newest_removed(conn: &Connection) -> Result<i64> {
    Ok(
        conn.query_row("SELECT coalesce(max(id), 0) FROM sync_removed", [], |r| {
            r.get(0)
        })?,
    )
}

/// After a round's changes are in: a record or letter ticked twice for an application, and an item
/// used twice in one place, are one again (the older row stays, on every computer). What this
/// computer has on a copy of a Library item that another one folded into its twin goes to that
/// twin; `since` is `newest_removed` from before. These are changes of this computer's own: the
/// triggers must be on.
pub(super) fn settle(conn: &Connection, since: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM application_items WHERE EXISTS (SELECT 1 FROM application_items k
           WHERE k.application_id = application_items.application_id AND k.id < application_items.id
             AND k.entry_id IS application_items.entry_id AND k.letter_id IS application_items.letter_id)",
        [],
    )?;
    library::join_uses(conn)?;
    let mut st =
        conn.prepare("SELECT data FROM sync_removed WHERE id > ?1 AND tbl = 'library_items'")?;
    let gone: Vec<String> = st
        .query_map([since], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for data in gone {
        let row: Map<String, Json> = serde_json::from_str(&data).unwrap_or_default();
        let text = |c: &str| row.get(c).and_then(Json::as_str);
        let (notes, file, entry) = (text("notes"), text("file_path"), text("bibtex"));
        if notes.is_none() && file.is_none() {
            continue;
        }
        let twin: Option<i64> = conn
            .query_row(
                "SELECT min(id) FROM library_items WHERE bibtex = ?1",
                [entry],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if let Some(twin) = twin {
            library::hand_over(conn, twin, notes, file)?;
        }
    }
    Ok(())
}
