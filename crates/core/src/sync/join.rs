//! Adding a device: one writes a snapshot of everything, the new one starts from it.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::Connection;
use rusqlite::types::Value;
use serde_json::{Map, Value as Json};
use zeroize::Zeroizing;

use super::vault::{self, Header};
use super::{
    CODE, COPY, DEVICE, FROM, HLC, OLDER, Op, STOPPED, apply, capture, hlc, run, schema, set_state,
    start, state,
};
use crate::db::Key;
use crate::{Error, Result};

/// "Add a device": writes a fresh snapshot of everything, so the new device is up to date in one
/// step, and returns the sync code to type there.
pub fn add_device(conn: &Connection) -> Result<Zeroizing<String>> {
    let Some(m) = super::me(conn)? else {
        return Err(super::off());
    };
    let lost = run(conn)?.lost;
    if !lost.is_empty() {
        let from = lost.join(", ");
        return Err(Error::Rule(format!(
            "This computer is missing changes from {from}, so a copy made here would miss them too. Choose Add a device on {from} instead. If you no longer use {from}, remove it under Devices, then try again here."
        )));
    }
    let mut covers: BTreeMap<String, u64> = super::peers(conn)?;
    covers.insert(m.id.clone(), super::seq(conn)?);
    let stamp = hlc::next(
        &state(conn, HLC)?.unwrap_or_default(),
        super::now_ms(),
        &m.id,
    );
    set_state(conn, HLC, &stamp)?;
    let header = Header {
        v: 1,
        schema: schema(conn)?,
        device: m.id.clone(),
        seq: 0,
        covers,
    };
    let name = vault::snapshot_name(&stamp, &m.id);
    set_state(
        conn,
        COPY,
        &serde_json::to_string(&(&name, &header.covers)).unwrap_or_default(),
    )?;
    let copy = vault::encode(&header, &everything(conn)?);
    vault::write(&m.root, &name, &m.key, &copy)?;
    Ok(Zeroizing::new(state(conn, CODE)?.unwrap_or_default()))
}

/// Leaves a copy of everything in the sync folder once a week (owner, 31 December 2026): the
/// folder and the sync code then give the data back after every computer is lost.
pub(super) fn leave_safe_copy(conn: &Connection, m: &super::Me) -> Result<()> {
    if !vault::safe_due(&m.root, &m.id) {
        return Ok(());
    }
    let header = Header {
        v: 1,
        schema: schema(conn)?,
        device: m.id.clone(),
        seq: 0,
        covers: BTreeMap::new(),
    };
    let copy = Zeroizing::new(vault::encode(&header, &everything(conn)?));
    vault::put_safe(&m.root, &m.key, &m.id, &copy)
}

/// Every synced row with each field's own stamp, the rows known to be deleted, and the changes
/// still waiting here (they count as read, so nothing else brings them to the new device).
fn everything(conn: &Connection) -> Result<Vec<Op>> {
    let mut ops = Vec::new();
    let mut stamps = conn.prepare("SELECT col, hlc FROM sync_fields WHERE tbl = ?1 AND id = ?2")?;
    for (t, pk) in capture::TABLES {
        let cols: Vec<String> = capture::columns(conn, t)?
            .into_iter()
            .filter(|c| c != pk)
            .collect();
        let mut st = conn.prepare(&format!("SELECT {pk} FROM main.{t}"))?;
        let ids: Vec<Value> = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in ids {
            if t == "settings" && matches!(&id, Value::Text(k) if capture::local_setting(k)) {
                continue;
            }
            let Some(set) = capture::read_row(conn, t, pk, &id, &cols)? else {
                continue;
            };
            let known: BTreeMap<String, String> = stamps
                .query_map(rusqlite::params![t, id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            // a field never edited while syncing has no stamp on any device: it stays so here
            let mut at: Map<String, Json> = cols
                .iter()
                .map(|c| (c.clone(), known.get(c).cloned().unwrap_or_default().into()))
                .collect();
            if let Some(back) = known.get("+") {
                at.insert("+".into(), back.clone().into());
            }
            ops.push(Op {
                h: at
                    .values()
                    .filter_map(Json::as_str)
                    .max()
                    .unwrap_or_default()
                    .to_owned(),
                t: t.into(),
                id: capture::key_json(&id),
                set: Some(set),
                del: false,
                was: Map::new(),
                at,
            });
        }
    }
    let mut st = conn.prepare(
        "SELECT tbl, id, hlc FROM sync_fields d WHERE col = '-' AND NOT EXISTS
           (SELECT 1 FROM sync_fields b WHERE b.tbl = d.tbl AND b.id = d.id AND b.col = '+' AND b.hlc > d.hlc)",
    )?;
    let dead: Vec<(String, Value, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    ops.extend(
        dead.into_iter()
            .map(|(t, id, h)| Op::delete(&t, capture::key_json(&id), h)),
    );
    ops.extend(apply::pending(conn)?);
    Ok(ops)
}

/// What to do when no other computer can write a new copy.
const NO_OTHER: &str = "If you have no other computer with Bagel, restore a backup instead.";

struct Snapshot {
    key: Key,
    name: String,
    header: Header,
    ops: Vec<Op>,
}

fn snapshot(conn: &Connection, folder: &Path, code: &str) -> Result<Snapshot> {
    let key = vault::key_of(code)?;
    let root = vault::root(folder);
    vault::check(&root, &key)?;
    let (name, age) = vault::snapshots(&root).pop().ok_or_else(|| {
        Error::Rule(format!("There's no copy to join from yet. On the other computer choose Add a device, wait for its drive to finish syncing, then try again. {NO_OTHER}"))
    })?;
    // what changed after it was made may already be gone from the folder
    if age >= vault::JOIN_WITHIN {
        return Err(Error::Rule(format!(
            "The copy to join from is more than 7 days old. On the other computer choose Add a device again. {NO_OTHER}"
        )));
    }
    if vault::roster(&root, &key)
        .devices
        .iter()
        .any(|d| d.from == name)
    {
        return Err(Error::Rule(format!(
            "Another computer already joined with that copy. On a computer that syncs, choose Add a device again. {NO_OTHER}"
        )));
    }
    let (header, ops) = vault::read(&root, &name, &key)
        .and_then(|b| vault::decode(&b))
        .ok_or_else(|| {
            Error::Rule(
                "The copy to join from hasn't finished syncing to this computer yet. Try again in a minute."
                    .into(),
            )
        })?;
    if header.schema > schema(conn)? {
        return Err(super::update_needed());
    }
    Ok(Snapshot {
        key,
        name,
        header,
        ops,
    })
}

/// Whether `join` would work, checked before asking to replace this computer's data.
pub fn can_join(conn: &Connection, folder: &Path, code: &str) -> Result<()> {
    snapshot(conn, folder, code).map(drop)
}

/// The newest whole copy in a sync folder that `join` refuses: one left each week, or one for
/// joining that is used already or too old. After losing every computer it may be all there is.
fn left_copy(conn: &Connection, folder: &Path, code: &str) -> Result<Option<Snapshot>> {
    let key = vault::key_of(code)?;
    let root = vault::root(folder);
    vault::check(&root, &key)?;
    let mine = schema(conn)?;
    let mut names = vault::safe_copies(&root);
    names.extend(vault::snapshots(&root).into_iter().map(|(name, _)| name));
    names.sort_by_key(|name| std::cmp::Reverse(vault::made(name)));
    for name in names {
        let read = vault::read(&root, &name, &key).and_then(|b| vault::decode(&b));
        if let Some((header, ops)) = read.filter(|(h, _)| h.schema <= mine) {
            return Ok(Some(Snapshot {
                key,
                name,
                header,
                ops,
            }));
        }
    }
    Ok(None)
}

/// When the copy that [`load_copy`] would load was made, in Unix milliseconds.
pub fn copy_left(conn: &Connection, folder: &Path, code: &str) -> Option<u64> {
    let s = left_copy(conn, folder, code).ok()??;
    Some(vault::made(&s.name))
}

/// Puts a copy from the sync folder in place of this device's data (the app backs it up first)
/// without joining: sync stays off. For when no computer is left to join.
pub fn load_copy(conn: &Connection, folder: &Path, code: &str) -> Result<()> {
    if super::is_on(conn)? {
        return Err(Error::Rule("Turn sync off on this computer first.".into()));
    }
    let s = left_copy(conn, folder, code)?
        .ok_or_else(|| Error::Rule("There's no whole copy in that sync folder any more.".into()))?;
    let tx = conn.unchecked_transaction()?;
    clear(&tx)?;
    apply(&tx, &s.ops, "")?;
    // the stamps and what waited belong to syncing
    super::forget(&tx)?;
    tx.execute_batch("DROP TABLE IF EXISTS temp.sync_off;")?;
    tx.commit()?;
    Ok(())
}

/// Empties every synced table, without that being noted as something to send.
fn clear(tx: &Connection) -> Result<()> {
    // `apply` turns noting on again
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sync_off (x); INSERT INTO sync_off VALUES (1);",
    )?;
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
        "DELETE FROM search_index; DELETE FROM sync_conflicts; DELETE FROM sync_removed;
         DELETE FROM recently_removed;
         DELETE FROM settings WHERE key LIKE 'bib_read.%';",
    )?;
    Ok(())
}

/// Joins a sync folder from this device: this device's Bagel data is replaced by the newest
/// snapshot (the app backs it up first), all of it or nothing. Settings that belong to this
/// device stay. Also how a device that fell behind or was removed starts again: what it hasn't
/// sent goes out first, unless it was stopped (`unsent` says whether something would be lost).
pub fn join(conn: &Connection, folder: &Path, code: &str, name: &str) -> Result<()> {
    let s = snapshot(conn, folder, code)?;
    let before = super::me(conn)?;
    let again = before
        .as_ref()
        .is_some_and(|m| m.root == vault::root(folder));
    if again {
        // whatever stops this round is why it joins again
        let _ = run(conn);
    }
    let older = state(conn, STOPPED)?.is_some_and(|why| why == OLDER);
    let tx = conn.unchecked_transaction()?;
    // this device's own places for links and Library files go with those, and come back with
    // them; from another folder, the same number can be another link, so its path must be the same
    tx.execute_batch(
        "CREATE TEMP TABLE kept_paths AS SELECT p.link_id, p.path, l.path AS shared
           FROM link_local_paths p JOIN links l ON l.id = p.link_id;
         CREATE TEMP TABLE kept_files AS SELECT id, file_path FROM library_items;",
    )?;
    clear(&tx)?;
    start(&tx, folder, &vault::code_of(&s.key), name)?;
    set_state(&tx, FROM, &s.name)?;
    apply(&tx, &s.ops, &state(&tx, DEVICE)?.unwrap_or_default())?;
    tx.execute(
        "INSERT OR IGNORE INTO link_local_paths SELECT k.link_id, k.path FROM kept_paths k
           JOIN links l ON l.id = k.link_id WHERE ?1 OR l.path = k.shared",
        [again],
    )?;
    tx.execute(
        "DELETE FROM settings WHERE key LIKE 'links.library.%' AND NOT EXISTS
           (SELECT 1 FROM library_items i JOIN kept_files k ON k.id = i.id
             WHERE settings.key = 'links.library.' || i.id AND (?1 OR i.file_path = k.file_path))",
        [again],
    )?;
    tx.execute_batch("DROP TABLE kept_paths; DROP TABLE kept_files;")?;
    for (d, at) in s.header.covers {
        tx.execute(
            "INSERT OR REPLACE INTO sync_peers (device, seq) VALUES (?1, ?2)",
            rusqlite::params![d, i64::try_from(at).unwrap_or(0)],
        )?;
    }
    tx.commit()?;
    // joining again: the entry from before would wait for a computer that no longer reads. But
    // where this data is a copy, that entry can be of the computer it was copied from
    if let Some(m) = before.filter(|_| !older) {
        let _ = vault::leave(&m.root, &m.key, &m.id);
    }
    // it has joined, whatever this first round says: the next one reports a problem that stays
    let _ = run(conn);
    // and without it files are asked for in Settings › Files
    let _ = crate::files::found_in(conn, folder);
    Ok(())
}
