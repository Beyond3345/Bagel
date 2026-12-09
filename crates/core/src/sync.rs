//! Sync between devices through a folder the user's own sync drive carries (OneDrive, Dropbox,
//! Synology Drive): docs/sync-plan.md. Local changes are captured by triggers (`capture`), stamped
//! with a hybrid clock (`hlc`), written sealed into `.bagelSync` (`vault`) and merged per field on
//! the other side (`apply`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};
use serde_json::Map;
use zeroize::Zeroizing;

use crate::db::Key;
use crate::{Error, Result};

pub mod apply;
pub mod capture;
mod history;
pub mod hlc;
pub mod vault;

pub use apply::{Conflict, apply};
pub use capture::{Op, flush, install};
pub use history::{Listed, clear_conflicts, conflicts, removed, restore};
use vault::{Device, Header};

/// This device's latest clock stamp (local or seen).
pub(crate) const HLC: &str = "sync.hlc";
/// The folder `.bagelSync` sits in, on this device.
pub const FOLDER: &str = "sync.folder";
const CODE: &str = "sync.code";
const DEVICE: &str = "sync.device";
const NAME: &str = "sync.name";
const SEQ: &str = "sync.seq";
const JOINED: &str = "sync.joined";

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

fn start(conn: &Connection, folder: &Path, code: &str, name: &str) -> Result<()> {
    let text = folder.to_str().ok_or_else(|| {
        Error::Rule(
            "That folder's name has characters that aren't valid text. Choose another.".into(),
        )
    })?;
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
    vault::create(&vault::root(folder), &key, &new_device_id()?)?;
    start(conn, folder, &code, name)?;
    run(conn)?;
    Ok(code)
}

/// "Add a device": writes a fresh snapshot of everything, so the new device is up to date in one
/// step, and returns the sync code to type there.
pub fn add_device(conn: &Connection) -> Result<Zeroizing<String>> {
    let Some(m) = me(conn)? else {
        return Err(off());
    };
    run(conn)?;
    let mut covers: BTreeMap<String, u64> = peers(conn)?;
    covers.insert(m.id.clone(), seq(conn)?);
    // rows never edited since sync was turned on carry this snapshot's own stamp
    let stamp = hlc::next(&state(conn, HLC)?.unwrap_or_default(), now_ms(), &m.id);
    set_state(conn, HLC, &stamp)?;
    let fallback = stamp.clone();
    let mut ops = Vec::new();
    for (t, pk) in capture::TABLES {
        let cols: Vec<String> = capture::columns(conn, t)?
            .into_iter()
            .filter(|c| c != pk)
            .collect();
        let mut st = conn.prepare(&format!("SELECT {pk} FROM main.{t}"))?;
        let ids: Vec<rusqlite::types::Value> = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            if t == "settings"
                && matches!(&id, rusqlite::types::Value::Text(k) if capture::local_setting(k))
            {
                continue;
            }
            let Some(set) = capture::read_row(conn, t, pk, &id, &cols)? else {
                continue;
            };
            let h: Option<String> = conn
                .query_row(
                    "SELECT max(hlc) FROM sync_fields WHERE tbl = ?1 AND id = ?2",
                    rusqlite::params![t, id],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            ops.push(Op {
                h: h.unwrap_or_else(|| fallback.clone()),
                t: t.into(),
                id: capture::key_json(&id),
                set: Some(set),
                del: false,
                was: Map::new(),
            });
        }
    }
    let mut st = conn.prepare("SELECT tbl, id, hlc FROM sync_fields WHERE col = '-'")?;
    let dead: Vec<(String, rusqlite::types::Value, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (t, id, h) in dead {
        ops.push(Op {
            h,
            t,
            id: capture::key_json(&id),
            set: None,
            del: true,
            was: Map::new(),
        });
    }
    let header = Header {
        v: 1,
        schema: schema(conn)?,
        device: m.id.clone(),
        seq: 0,
        covers,
    };
    let name = format!(
        "snap/{}-{}.snap",
        stamp.split('-').take(2).collect::<Vec<_>>().join("-"),
        m.id
    );
    vault::write(&m.root, &name, &m.key, &vault::encode(&header, &ops))?;
    Ok(Zeroizing::new(state(conn, CODE)?.unwrap_or_default()))
}

/// Joins a sync folder from this device: this device's Bagel data is replaced by the newest
/// snapshot (the app backs it up first). Settings that belong to this device stay.
pub fn join(conn: &Connection, folder: &Path, code: &str, name: &str) -> Result<()> {
    let key = vault::key_of(code)?;
    let root = vault::root(folder);
    vault::check(&root, &key)?;
    let snap = vault::latest_snapshot(&root).ok_or_else(|| {
        Error::Rule("There's no snapshot to join from yet. On the other computer choose Add a device first.".into())
    })?;
    let (header, ops) = vault::read(&root, &snap, &key)
        .and_then(|b| vault::decode(&b))
        .ok_or_else(|| {
            Error::Rule(
                "The snapshot hasn't finished syncing to this computer yet. Try again in a minute."
                    .into(),
            )
        })?;
    if header.schema > schema(conn)? {
        return Err(update_needed());
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;
    for (t, _) in capture::TABLES.iter().rev() {
        if *t == "settings" {
            let keys: Vec<String> = {
                let mut st = tx.prepare("SELECT key FROM settings")?;
                st.query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?
            };
            for k in keys.iter().filter(|k| !capture::local_setting(k)) {
                tx.execute("DELETE FROM settings WHERE key = ?1", [k])?;
            }
        } else {
            tx.execute(&format!("DELETE FROM main.{t}"), [])?;
        }
    }
    tx.execute_batch(
        "DELETE FROM search_index; DELETE FROM sync_fields; DELETE FROM sync_dirty; DELETE FROM sync_pending;
         DELETE FROM sync_peers; DELETE FROM sync_conflicts; DELETE FROM sync_removed;",
    )?;
    tx.commit()?;
    start(conn, folder, &vault::code_of(&key), name)?;
    apply(conn, &ops, &state(conn, DEVICE)?.unwrap_or_default())?;
    for (d, s) in header.covers {
        conn.execute(
            "INSERT OR REPLACE INTO sync_peers (device, seq) VALUES (?1, ?2)",
            rusqlite::params![d, i64::try_from(s).unwrap_or(0)],
        )?;
    }
    run(conn).map(|_| ())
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

/// What one round did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub received: usize,
    pub conflicts: Vec<Conflict>,
    /// Changes waiting for their row or parent to arrive.
    pub waiting: usize,
    /// A peer runs a newer Bagel: its changes wait until this one is updated.
    pub update_needed: bool,
    /// Batches deleted because every device has read them.
    pub pruned: usize,
}

/// One round: write what changed here, apply what the peers wrote, record how far this device
/// has read, and delete this device's batches every registered device has read.
pub fn run(conn: &Connection) -> Result<Report> {
    let Some(m) = me(conn)? else {
        return Err(off());
    };
    vault::check(&m.root, &m.key)?;
    let mut report = Report::default();
    let ops = flush(conn, &m.id, now_ms())?;
    let mut my_seq = seq(conn)?;
    let mine = schema(conn)?;
    if !ops.is_empty() {
        my_seq += 1;
        let h = Header {
            v: 1,
            schema: mine,
            device: m.id.clone(),
            seq: my_seq,
            covers: BTreeMap::new(),
        };
        vault::write(
            &m.root,
            &vault::log_name(&m.id, my_seq),
            &m.key,
            &vault::encode(&h, &ops),
        )?;
        set_state(conn, SEQ, &my_seq.to_string())?;
        report.sent = ops.len();
    }
    let mut read = peers(conn)?;
    for peer in vault::log_devices(&m.root, &m.id) {
        let mut at = read.get(&peer).copied().unwrap_or(0);
        // apply in order and stop at a gap or a file that isn't whole yet
        while let Some(bytes) = vault::read(&m.root, &vault::log_name(&peer, at + 1), &m.key) {
            let Some((h, ops)) = vault::decode(&bytes) else {
                break;
            };
            if h.schema > mine {
                report.update_needed = true;
                break;
            }
            report.conflicts.extend(apply(conn, &ops, &m.id)?);
            report.received += ops.len();
            at += 1;
            conn.execute(
                "INSERT OR REPLACE INTO sync_peers (device, seq) VALUES (?1, ?2)",
                rusqlite::params![peer, i64::try_from(at).unwrap_or(0)],
            )?;
        }
        read.insert(peer, at);
    }
    let me_entry = Device {
        id: m.id.clone(),
        name: m.name,
        joined: m.joined,
        seen: now_ms(),
        schema: mine,
        seq: my_seq,
        read,
    };
    vault::put_device(&m.root, &m.key, &me_entry)?;
    let others: Vec<Device> = vault::devices(&m.root, &m.key)
        .into_iter()
        .filter(|d| d.id != m.id)
        .collect();
    let upto = others
        .iter()
        .map(|d| d.read.get(&m.id).copied().unwrap_or(0))
        .min()
        .unwrap_or(my_seq);
    report.pruned = vault::prune(&m.root, &m.id, upto)?;
    vault::prune_snapshots(&m.root, &m.id)?;
    report.waiting = usize::try_from(conn.query_row(
        "SELECT count(*) FROM sync_pending",
        [],
        |r| r.get::<_, i64>(0),
    )?)
    .unwrap_or(0);
    Ok(report)
}

/// The devices in the sync folder, this one included.
pub fn devices(conn: &Connection) -> Result<Vec<Device>> {
    let Some(m) = me(conn)? else {
        return Ok(Vec::new());
    };
    Ok(vault::devices(&m.root, &m.key))
}

/// The folder `.bagelSync` is in, on this device.
pub fn state_folder(conn: &Connection) -> Result<Option<String>> {
    state(conn, FOLDER)
}

pub fn this_device(conn: &Connection) -> Result<Option<String>> {
    state(conn, DEVICE)
}

/// The sync code again (Settings › Sync › Show sync code).
pub fn code(conn: &Connection) -> Result<Option<Zeroizing<String>>> {
    Ok(state(conn, CODE)?.map(Zeroizing::new))
}

/// Remove device: it stops holding back the deletion of what everyone else has read. It must
/// join again to sync.
pub fn remove_device(conn: &Connection, id: &str) -> Result<()> {
    let Some(m) = me(conn)? else {
        return Err(off());
    };
    if id == m.id {
        return Err(Error::Rule(
            "To stop syncing this computer, turn sync off instead.".into(),
        ));
    }
    vault::remove_device(&m.root, id)?;
    conn.execute("DELETE FROM sync_peers WHERE device = ?1", [id])?;
    Ok(())
}

/// Stops syncing on this device; the folder and the other devices are left as they are.
pub fn turn_off(conn: &Connection) -> Result<()> {
    if let Some(m) = me(conn)? {
        let _ = vault::remove_device(&m.root, &m.id);
    }
    for k in [FOLDER, CODE, DEVICE, NAME, SEQ, JOINED, HLC] {
        conn.execute("DELETE FROM settings WHERE key = ?1", [k])?;
    }
    conn.execute_batch("DROP TABLE IF EXISTS temp.sync_off; DELETE FROM sync_dirty;")?;
    for (t, _) in capture::TABLES {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS temp.sync_i_{t}; DROP TRIGGER IF EXISTS temp.sync_u_{t}; DROP TRIGGER IF EXISTS temp.sync_d_{t};"
        ))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_folder;
