//! Sync between devices through a folder the user's own sync drive carries (OneDrive, Dropbox,
//! Synology Drive): docs/sync-plan.md. Local changes are captured by triggers (`capture`), stamped
//! with a hybrid clock (`hlc`) and merged per field on the other side (`apply`).

use rusqlite::{Connection, OptionalExtension};

use crate::Result;

pub mod apply;
pub mod capture;
pub mod hlc;

pub use apply::{Conflict, apply};
pub use capture::{Op, flush, install};

/// This device's latest clock stamp (local or seen); kept on this device only.
pub(crate) const HLC: &str = "sync.hlc";

pub(crate) fn state(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?)
}

pub(crate) fn set_state(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
        rusqlite::params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
