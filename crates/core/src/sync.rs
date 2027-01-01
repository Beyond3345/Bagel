//! Sync between devices through a folder the user's own sync drive carries (OneDrive, Dropbox,
//! Synology Drive): docs/sync-plan.md. Local changes are captured by triggers (`capture`), stamped
//! with a hybrid clock (`hlc`), written sealed into `.bagelSync` (`vault`) and merged per field on
//! the other side (`apply`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use zeroize::Zeroizing;

use crate::db::Key;
use crate::{Error, Result};

pub mod apply;
pub mod capture;
mod clash;
mod doubles;
mod history;
pub mod hlc;
mod join;
mod reindex;
mod removed;
mod round;
pub mod vault;
mod words;

pub use apply::{Conflict, apply};
pub use capture::{Op, flush, install};
pub use history::{Listed, clear_conflicts, conflict_count, conflicts, lists_mark, use_other};
pub use join::{add_device, can_join, copy_left, join, load_copy};
pub(crate) use removed::forget_old_removals;
pub use removed::{Removed, removed, restore};
pub use round::{Peer, Report, heavy, read_so_far, run, unsent};
use vault::Device;

/// Reading and writing any synced row by its table's name: Undo does too.
pub(crate) mod rows {
    pub(crate) use super::apply::{broke, insert, parents, update};
    pub(crate) use super::capture::{TABLES, columns, from_json, read_row, to_json};
    pub(crate) use super::reindex::reindex;
    pub(crate) use super::words::name_of;
}

/// This device's latest clock stamp (local or seen).
pub(crate) const HLC: &str = "sync.hlc";
/// The folder `.bagelSync` sits in, on this device.
pub const FOLDER: &str = "sync.folder";
const CODE: &str = "sync.code";
const DEVICE: &str = "sync.device";
const NAME: &str = "sync.name";
const SEQ: &str = "sync.seq";
const JOINED: &str = "sync.joined";
/// The snapshot this device joined from.
const FROM: &str = "sync.from";
/// The snapshot this device made last, and how far it reads each log.
const COPY: &str = "sync.copy";
/// How far this device has deleted its own log.
const GONE: &str = "sync.gone";
/// Why this device may no longer sync until it joins again (`REMOVED` or `OLDER`).
const STOPPED: &str = "sync.stopped";
/// Since when changes wait for something that hasn't arrived (Unix milliseconds).
const WAITING: &str = "sync.waiting";
const REMOVED: &str = "removed";
const OLDER: &str = "older";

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

fn now_ms() -> u64 {
    u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0)
}

fn schema(conn: &Connection) -> Result<usize> {
    let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok(usize::try_from(v).unwrap_or(0))
}

/// What a device needs to sync, read from its settings.
struct Me {
    root: PathBuf,
    key: Key,
    id: String,
    name: String,
    joined: String,
}

fn me(conn: &Connection) -> Result<Option<Me>> {
    let (Some(folder), Some(code), Some(id)) = (
        state(conn, FOLDER)?,
        state(conn, CODE)?,
        state(conn, DEVICE)?,
    ) else {
        return Ok(None);
    };
    Ok(Some(Me {
        root: vault::root(Path::new(&folder)),
        key: vault::key_of(&code)?,
        id,
        name: state(conn, NAME)?.unwrap_or_default(),
        joined: state(conn, JOINED)?.unwrap_or_default(),
    }))
}

pub fn is_on(conn: &Connection) -> Result<bool> {
    Ok(state(conn, DEVICE)?.is_some())
}

fn new_device_id() -> Result<String> {
    let mut b = [0u8; 4];
    crate::lock::random(&mut b)?;
    Ok(format!("{:08x}", u32::from_be_bytes(b)))
}

/// Forgets everything about syncing before now (a new start has a new id, and never goes on
/// with old numbers or stamps). What sync removed or replaced stays listed.
fn forget(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM settings WHERE key LIKE 'sync.%'; DELETE FROM sync_fields;
         DELETE FROM sync_dirty; DELETE FROM sync_pending; DELETE FROM sync_peers;
         DELETE FROM sync_outbox;",
    )?;
    Ok(())
}

fn start(conn: &Connection, folder: &Path, code: &str, name: &str) -> Result<()> {
    let text = folder.to_str().ok_or_else(|| {
        Error::Rule(
            "That folder's name has characters that aren't valid text. Choose another.".into(),
        )
    })?;
    forget(conn)?;
    set_state(conn, FOLDER, text)?;
    set_state(conn, CODE, code)?;
    set_state(conn, DEVICE, &new_device_id()?)?;
    set_state(conn, NAME, name.trim())?;
    set_state(conn, SEQ, "0")?;
    set_state(
        conn,
        JOINED,
        &chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string(),
    )?;
    install(conn)
}

/// Turns sync on with a new key: makes `<folder>/.bagelSync` and returns the sync code (shown
/// once; the other computers join with it).
pub fn turn_on(conn: &Connection, folder: &Path, name: &str) -> Result<Zeroizing<String>> {
    let mut key = Key::default();
    crate::lock::random(key.as_mut())?;
    let code = vault::code_of(&key);
    let tx = conn.unchecked_transaction()?;
    start(&tx, folder, &code, name)?;
    vault::create(&vault::root(folder), &key, &new_device_id()?)?;
    tx.commit()?;
    run(conn)?;
    Ok(code)
}

/// Whether `folder` holds a sync folder already, from before or from another computer.
pub fn has_folder(folder: &Path) -> bool {
    vault::root(folder).join(vault::MARKER).exists()
}

/// Turns sync on where a sync folder is already: the old one is renamed beside the new one, never
/// deleted, and goes back if sync can't be turned on. Computers still using the old one stop with
/// a message, keep their changes, and have to join again.
pub fn start_over(conn: &Connection, folder: &Path, name: &str) -> Result<Zeroizing<String>> {
    if is_on(conn)? {
        return Err(Error::Rule("Turn sync off on this computer first.".into()));
    }
    let root = vault::root(folder);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let old = folder.join(format!("{}-old-{stamp}", vault::DIR));
    std::fs::rename(&root, &old)?;
    let r = turn_on(conn, folder, name);
    // on, but the first round failed: the new folder is in use and the round is tried again
    if r.is_err() && !is_on(conn)? {
        // only what `create` may have made; a folder with anything else in it stays
        let _ = std::fs::remove_file(root.join(vault::MARKER));
        let _ = std::fs::remove_dir(&root);
        std::fs::rename(&old, &root)?;
    }
    r
}

fn off() -> Error {
    Error::Rule("Sync is off on this computer.".into())
}

fn update_needed() -> Error {
    Error::Rule(
        "Another computer has a newer Bagel. Update Bagel on this computer to keep syncing.".into(),
    )
}

fn seq(conn: &Connection) -> Result<u64> {
    Ok(state(conn, SEQ)?.and_then(|s| s.parse().ok()).unwrap_or(0))
}

fn peers(conn: &Connection) -> Result<BTreeMap<String, u64>> {
    let mut st = conn.prepare("SELECT device, seq FROM sync_peers")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    Ok(rows
        .filter_map(std::result::Result::ok)
        .map(|(d, s)| (d, u64::try_from(s).unwrap_or(0)))
        .collect())
}

/// The devices in the sync folder, this one included.
pub fn devices(conn: &Connection) -> Result<Vec<Device>> {
    let Some(m) = me(conn)? else {
        return Ok(Vec::new());
    };
    Ok(vault::roster(&m.root, &m.key).devices)
}

/// Goes on in `folder`, where this computer's sync folder is now. Refused when what is there is
/// another one, or none.
pub fn move_to(conn: &Connection, folder: &Path) -> Result<()> {
    let Some(m) = me(conn)? else {
        return Err(off());
    };
    let text = folder.to_str().ok_or_else(|| {
        Error::Rule(
            "That folder's name has characters that aren't valid text. Choose another.".into(),
        )
    })?;
    vault::check(&vault::root(folder), &m.key)?;
    set_state(conn, FOLDER, text)
}

/// The folder `.bagelSync` is in, on this device.
pub fn state_folder(conn: &Connection) -> Result<Option<String>> {
    state(conn, FOLDER)
}

pub fn this_device(conn: &Connection) -> Result<Option<String>> {
    state(conn, DEVICE)
}

/// What this computer is called on the others.
pub fn this_name(conn: &Connection) -> Result<Option<String>> {
    state(conn, NAME)
}

/// The sync code again (Settings › Sync › Show sync code).
pub fn code(conn: &Connection) -> Result<Option<Zeroizing<String>>> {
    Ok(state(conn, CODE)?.map(Zeroizing::new))
}

/// Remove device: it stops holding back the deletion of what everyone else has read, and stops
/// syncing when it next tries. How far this device had read it is kept, so what it wrote before
/// is neither read twice nor waited for.
pub fn remove_device(conn: &Connection, id: &str) -> Result<()> {
    let Some(m) = me(conn)? else {
        return Err(off());
    };
    if id == m.id {
        return Err(Error::Rule(
            "To stop syncing this computer, turn sync off instead.".into(),
        ));
    }
    vault::remove_device(&m.root, &m.key, id)
}

/// Why this computer may no longer sync until it joins again, in words for the user.
pub fn stopped(conn: &Connection) -> Result<Option<String>> {
    Ok(state(conn, STOPPED)?.map(|why| stop_words(&why).to_owned()))
}

fn stop_words(why: &str) -> &'static str {
    if why == REMOVED {
        "This computer was removed from sync on another computer, so its changes no longer go out. To sync again, choose Add a device there, then join again here. That replaces this computer's data: changes made here since it was removed stay only in a backup made first."
    } else {
        "This computer's data is older than what it already synced, for example after restoring a copy, so it can't go on from here. Choose Add a device on another computer, then join again here. That replaces this computer's data: changes made here since then stay only in a backup made first."
    }
}

/// Stops syncing on this device; the folder and the other devices are left as they are.
pub fn turn_off(conn: &Connection) -> Result<()> {
    if let Some(m) = me(conn)? {
        let _ = vault::leave(&m.root, &m.key, &m.id);
    }
    let tx = conn.unchecked_transaction()?;
    forget(&tx)?;
    tx.execute_batch("DROP TABLE IF EXISTS temp.sync_off;")?;
    for (t, _) in capture::TABLES {
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS temp.sync_i_{t}; DROP TRIGGER IF EXISTS temp.sync_u_{t}; DROP TRIGGER IF EXISTS temp.sync_d_{t};"
        ))?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_beta3;
#[cfg(test)]
mod tests_copy;
#[cfg(test)]
mod tests_doubles;
#[cfg(test)]
mod tests_everything;
#[cfg(test)]
mod tests_folder;
#[cfg(test)]
mod tests_leftovers;
#[cfg(test)]
mod tests_lists;
#[cfg(test)]
mod tests_merge;
// written for a disk that ignores case
#[cfg(test)]
#[cfg(target_os = "macos")]
mod tests_model;
#[cfg(test)]
mod tests_moves;
#[cfg(test)]
mod tests_order;
#[cfg(test)]
mod tests_places;
#[cfg(test)]
mod tests_rows;
#[cfg(test)]
mod tests_safety;
