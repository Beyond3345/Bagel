//! One round of syncing: write what changed here, apply what the peers wrote, record how far
//! this device has read, and delete what everyone has read.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::history::same_file;
use super::vault::{self, Device, Header};
use super::{COPY, WAITING, set_state, state};
use super::{Conflict, GONE, Me, OLDER, REMOVED, SEQ, STOPPED, apply, flush, now_ms, peers, seq};
use crate::{Error, Result};

const DAY: Duration = Duration::from_hours(24);
/// A device entry unreadable for this long is no longer reported or waited for:
/// a device in use writes its entry every minute.
const GIVE_UP: Duration = Duration::from_hours(30 * 24);
/// A gap this long between two rounds means Bagel was closed or the computer asleep.
const AWAY_MS: u64 = 5 * 60 * 1000;
/// How long the sync drive gets to catch up after that before a batch is called late.
const CATCH_UP: Duration = Duration::from_hours(1);
/// How often an entry that says nothing new is written all the same, so that the others see this
/// device is in use.
const SAY_AGAIN_MS: u64 = 60 * 60 * 1000;
/// A clock further ahead than this decides which of two edits wins, wrongly.
const CLOCK_MS: u64 = 10 * 60 * 1000;

/// What one round did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub sent: usize,
    pub received: usize,
    pub conflicts: Vec<Conflict>,
    /// Changes that have waited for more than a day for their row or parent to arrive.
    pub waiting: usize,
    /// A peer runs a newer Bagel: its changes wait until this one is updated.
    pub update_needed: bool,
    /// Batches deleted because every device has read them.
    pub pruned: usize,
    /// Devices whose next changes were deleted before this one read them: it must join again.
    pub lost: Vec<String>,
    /// Devices whose next changes have been missing or unreadable for more than a day.
    pub late: Vec<String>,
    /// A device's entry in the sync folder hasn't been readable for more than a day, and may
    /// still be: after `GIVE_UP` it is left out, as nothing waits for it any more.
    pub unreadable: bool,
    /// A device whose clock is ahead of this one's, and by how many milliseconds.
    pub clock: Option<(String, u64)>,
    /// The other devices in the sync folder.
    pub peers: Vec<Peer>,
}

/// One round. An error leaves the changes made here kept and numbered for the next one.
pub fn run(conn: &Connection) -> Result<Report> {
    let Some(m) = super::me(conn)? else {
        return Err(super::off());
    };
    if let Some(why) = state(conn, STOPPED)? {
        return Err(Error::Rule(super::stop_words(&why).into()));
    }
    super::forget_old_removals(conn)?;
    let mine = super::schema(conn)?;
    collect(conn, &m, mine)?;
    if !m.root.is_dir() {
        return Err(Error::Rule(format!(
            "Bagel can't find its sync folder, {}. Check that the drive that carries it is connected and signed in. Your changes are kept and go out when it's back.",
            m.root.display()
        )));
    }
    vault::check(&m.root, &m.key)?;
    if let Some(why) = cut_off(conn, &m)? {
        set_state(conn, STOPPED, why)?;
        return Err(Error::Rule(super::stop_words(why).into()));
    }
    let mut report = Report {
        sent: send(conn, &m)?,
        ..Report::default()
    };
    let roster = vault::roster(&m.root, &m.key);
    let others: Vec<&Device> = roster.devices.iter().filter(|d| d.id != m.id).collect();
    let read = receive(conn, &m, mine, &others, &mut report)?;
    // each round, as the drive may bring a file after its row
    crate::links::follow_courses(conn)?;

    let joining = vault::joining(&m.root, &roster.devices);
    // a device may be about to need this log: one still joining, or one whose entry can't be read
    let hold = roster.unreadable.iter().any(|age| *age < GIVE_UP) || !joining.is_empty();
    let my_seq = seq(conn)?;
    let upto = if hold {
        0
    } else {
        let done = others.iter().map(|d| d.done_with(&m.id));
        done.min().unwrap_or(my_seq)
    };
    let gone = state(conn, GONE)?.and_then(|s| s.parse().ok()).unwrap_or(0);
    if upto > gone {
        set_state(conn, GONE, &upto.to_string())?;
    }
    let now = now_ms();
    let entry = Device {
        id: m.id.clone(),
        name: m.name.clone(),
        joined: m.joined.clone(),
        seen: now,
        schema: mine,
        seq: my_seq,
        read,
        gone: gone.max(upto),
        from: state(conn, super::FROM)?.unwrap_or_default(),
        keep: state(conn, COPY)?
            .and_then(|s| serde_json::from_str::<(String, _)>(&s).ok())
            .filter(|(name, _)| joining.contains(name))
            .map_or_default(|(_, covers)| covers),
    };
    // every minute otherwise, for the sync drive to carry to every computer
    let there = roster.devices.iter().find(|d| d.id == m.id);
    let same = there.is_some_and(|d| {
        now.abs_diff(d.seen) < SAY_AGAIN_MS
            && *d
                == Device {
                    seen: d.seen,
                    ..entry.clone()
                }
    });
    if !same {
        vault::put_device(&m.root, &m.key, &entry).map_err(unwritten)?;
    }
    report.pruned = vault::prune(&m.root, &m.id, upto)?;
    vault::prune_snapshots(&m.root, &m.key)?;
    // changes that wait for something aren't in the tables yet, but `everything` has them
    super::join::leave_safe_copy(conn, &m).map_err(unwritten)?;
    if !hold {
        let mut all = roster.devices.clone();
        all.retain(|d| d.id != m.id);
        all.push(entry);
        vault::prune_left(&m.root, &all)?;
    }

    let mut ages = roster.unreadable.iter();
    report.unreadable = ages.any(|age| (DAY..GIVE_UP).contains(age));
    report.clock = others
        .iter()
        .map(|d| (d.name.clone(), d.seen.saturating_sub(now)))
        .filter(|(_, ahead)| *ahead > CLOCK_MS)
        .max_by_key(|(_, ahead)| *ahead);
    report.waiting = waiting(conn)?;
    report.peers = seen(conn, &m.id, my_seq, &others)?;
    Ok(report)
}

/// How many changes wait for something that hasn't arrived, once that has lasted a day.
fn waiting(conn: &Connection) -> Result<usize> {
    let n = count(conn, "SELECT count(*) FROM sync_pending")?;
    if n == 0 {
        conn.execute("DELETE FROM settings WHERE key = ?1", [WAITING])?;
        return Ok(0);
    }
    let since = state(conn, WAITING)?.and_then(|s| s.parse::<u64>().ok());
    let Some(since) = since else {
        set_state(conn, WAITING, &now_ms().to_string())?;
        return Ok(0);
    };
    let long = Duration::from_millis(now_ms().saturating_sub(since)) > DAY;
    Ok(if long { n } else { 0 })
}

/// Whether the next round may take a moment: a file or a great many changes go out, or a large
/// batch is there to be read.
pub fn heavy(conn: &Connection) -> Result<bool> {
    const LARGE: u64 = 1_000_000;
    let Some(m) = super::me(conn)? else {
        return Ok(false);
    };
    let out: bool = conn.query_row(
        "SELECT (SELECT count(*) FROM sync_dirty) > 1000 OR EXISTS
           (SELECT 1 FROM sync_dirty d JOIN attachments a ON d.tbl = 'attachments' AND a.id = d.id
             WHERE length(a.bytes) > ?1)",
        [i64::try_from(LARGE).unwrap_or(0)],
        |r| r.get(0),
    )?;
    let read = peers(conn)?;
    Ok(out
        || vault::safe_due(&m.root, &m.id)
        || vault::log_devices(&m.root, &m.id).iter().any(|d| {
            let next = vault::log_name(d, read.get(d).copied().unwrap_or(0) + 1);
            std::fs::metadata(m.root.join(next)).is_ok_and(|f| f.len() > LARGE)
        }))
}

/// How many batches this device has read of all the others together. It goes up when changes
/// came in, also in a round that ends in an error.
pub fn read_so_far(conn: &Connection) -> Result<i64> {
    let sql = "SELECT coalesce(sum(seq), 0) FROM sync_peers";
    Ok(conn.query_row(sql, [], |r| r.get(0))?)
}

fn count(conn: &Connection, sql: &str) -> Result<usize> {
    let n: i64 = conn.query_row(sql, [], |r| r.get(0))?;
    Ok(usize::try_from(n).unwrap_or(0))
}

/// Whether changes made here still have to reach the sync folder.
pub fn unsent(conn: &Connection) -> Result<bool> {
    Ok(count(
        conn,
        "SELECT (SELECT count(*) FROM sync_outbox) + (SELECT count(*) FROM sync_dirty)",
    )? > 0)
}

/// Numbers what changed here as the next batch and keeps it until its file is written. After a
/// crash the same number is written again with the same changes.
fn collect(conn: &Connection, m: &Me, schema: usize) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let ops = flush(&tx, &m.id, now_ms())?;
    if !ops.is_empty() {
        let h = Header {
            v: 1,
            schema,
            device: m.id.clone(),
            seq: seq(&tx)? + 1,
            covers: BTreeMap::new(),
        };
        tx.execute(
            "INSERT INTO sync_outbox (seq, batch) VALUES (?1, ?2)",
            params![i64::try_from(h.seq).unwrap_or(0), vault::encode(&h, &ops)],
        )?;
        set_state(&tx, SEQ, &h.seq.to_string())?;
    }
    tx.commit()?;
    Ok(())
}

/// Writes the kept batches in order; returns how many changes went out.
fn send(conn: &Connection, m: &Me) -> Result<usize> {
    let mut st = conn.prepare("SELECT seq FROM sync_outbox ORDER BY seq")?;
    let waiting: Vec<i64> = st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut sent = 0;
    for s in waiting {
        let batch: Vec<u8> =
            conn.query_row("SELECT batch FROM sync_outbox WHERE seq = ?1", [s], |r| {
                r.get(0)
            })?;
        let name = vault::log_name(&m.id, u64::try_from(s).unwrap_or(0));
        vault::write(&m.root, &name, &m.key, &batch).map_err(unwritten)?;
        conn.execute("DELETE FROM sync_outbox WHERE seq = ?1", [s])?;
        sent += batch.split(|b| *b == b'\n').count() - 1; // the first line is the header
    }
    Ok(sent)
}

fn unwritten(e: Error) -> Error {
    match e {
        Error::Io(e) => Error::Rule(format!(
            "Bagel couldn't write to its sync folder. Check that the drive is connected and has space. Your changes are kept and go out next time. ({e})"
        )),
        e => e,
    }
}

/// Why this device may no longer write under its id, if so: another device removed it, or its
/// data is from before changes it already sent (a restored or copied data file), so it would
/// use their numbers again and the others would skip what it says.
fn cut_off(conn: &Connection, m: &Me) -> Result<Option<&'static str>> {
    if vault::is_removed(&m.root, &m.key, &m.id) {
        return Ok(Some(REMOVED));
    }
    let sent = vault::device(&m.root, &m.key, &m.id).map_or(0, |d| d.seq);
    let first: Option<i64> =
        conn.query_row("SELECT min(seq) FROM sync_outbox", [], |r| r.get(0))?;
    let next = first.map_or(seq(conn)? + 1, |s| u64::try_from(s).unwrap_or(0));
    Ok((next <= sent).then_some(OLDER))
}

/// When this connection's round before this one was (0 for its first), noting this one. Bagel
/// that was closed has a new connection.
fn last_round(conn: &Connection) -> Result<u64> {
    conn.execute_batch("CREATE TEMP TABLE IF NOT EXISTS sync_round (at INTEGER)")?;
    let last: Option<i64> =
        conn.query_row("SELECT max(at) FROM temp.sync_round", [], |r| r.get(0))?;
    conn.execute("DELETE FROM temp.sync_round", [])?;
    let now = i64::try_from(now_ms()).unwrap_or(0);
    conn.execute("INSERT INTO temp.sync_round VALUES (?1)", [now])?;
    Ok(last.and_then(|t| u64::try_from(t).ok()).unwrap_or(0))
}

/// Applies the peers' batches, each peer's up to one that is missing or isn't whole yet. All at
/// once, so they go in by stamp: a term one peer emptied and another then removed would, read
/// first, take the course that was moved out of it. Returns how far this device has read each peer.
fn receive(
    conn: &Connection,
    m: &Me,
    mine: usize,
    others: &[&Device],
    report: &mut Report,
) -> Result<BTreeMap<String, u64>> {
    let away = now_ms().saturating_sub(last_round(conn)?) > AWAY_MS;
    let mut read = peers(conn)?;
    let mut ids: BTreeSet<String> = vault::log_devices(&m.root, &m.id).into_iter().collect();
    ids.extend(others.iter().map(|d| d.id.clone()));
    let tx = conn.unchecked_transaction()?;
    let (mut all, mut newer_from) = (Vec::new(), BTreeSet::new());
    for peer in ids {
        let mut at = read.get(&peer).copied().unwrap_or(0);
        while let Some((h, ops)) = vault::read(&m.root, &vault::log_name(&peer, at + 1), &m.key)
            .and_then(|b| vault::decode(&b))
        {
            if h.schema > mine {
                newer_from.insert(peer.clone());
                break;
            }
            tx.execute(
                "INSERT INTO sync_peers (device, seq, got) VALUES (?1, ?2, ?3)
                 ON CONFLICT (device) DO UPDATE SET seq = ?2, got = ?3, stuck = NULL",
                params![
                    peer,
                    i64::try_from(at + 1).unwrap_or(0),
                    i64::try_from(now_ms()).unwrap_or(0)
                ],
            )?;
            all.extend(ops);
            at += 1;
        }
        read.insert(peer, at);
    }
    if !all.is_empty() {
        report.received = all.len();
        report.conflicts = apply(&tx, &all, &m.id)?;
        let twins = same_file(&tx, &all)?;
        apply::list(&tx, &twins)?;
        report.conflicts.extend(twins);
    }
    tx.commit()?;
    report.update_needed = !newer_from.is_empty();
    // a removed device has no entry: what is missing from it is no longer waited for
    for d in others.iter().filter(|d| !newer_from.contains(&d.id)) {
        let at = read.get(&d.id).copied().unwrap_or(0);
        if d.gone > at {
            report.lost.push(d.name.clone());
        } else if late(conn, m, d, at, away)? {
            report.late.push(d.name.clone());
        }
    }
    Ok(read)
}

/// Whether a peer's next batch has been missing for more than a day although it wrote it. A
/// sync drive may deliver files in any order, so a short wait is normal, and so is one after
/// Bagel was closed (`away`) and the drive perhaps with it.
fn late(conn: &Connection, m: &Me, d: &Device, at: u64, away: bool) -> Result<bool> {
    if at >= d.seq.max(vault::last_batch(&m.root, &d.id)) {
        conn.execute(
            "UPDATE sync_peers SET stuck = NULL WHERE device = ?1 AND stuck IS NOT NULL",
            [&d.id],
        )?;
        return Ok(false);
    }
    let now = i64::try_from(now_ms()).unwrap_or(0);
    // what is still missing once the drive has had time to catch up is said then, not before
    let latest = if away {
        now - i64::try_from(DAY.saturating_sub(CATCH_UP).as_millis()).unwrap_or(0)
    } else {
        i64::MIN
    };
    let since: i64 = conn.query_row(
        "INSERT INTO sync_peers (device, seq, stuck) VALUES (?1, ?2, ?3)
         ON CONFLICT (device) DO UPDATE SET stuck = max(coalesce(stuck, excluded.stuck), ?4)
         RETURNING stuck",
        params![d.id, i64::try_from(at).unwrap_or(0), now, latest],
        |r| r.get(0),
    )?;
    Ok(Duration::from_millis(u64::try_from(now - since).unwrap_or(0)) > DAY)
}

/// Another device, as Settings › Sync shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Peer {
    pub device: Device,
    /// When changes from it last arrived here (Unix milliseconds).
    pub got: Option<u64>,
    /// It has read everything this computer sent.
    pub up_to_date: bool,
    /// It has an older Bagel, which can't read this computer's changes.
    pub older: bool,
}

fn seen(conn: &Connection, me: &str, my_seq: u64, others: &[&Device]) -> Result<Vec<Peer>> {
    let mine = super::schema(conn)?;
    others
        .iter()
        .map(|&device| {
            let got: Option<Option<i64>> = conn
                .query_row(
                    "SELECT got FROM sync_peers WHERE device = ?1",
                    [&device.id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(Peer {
                got: got.flatten().and_then(|t| u64::try_from(t).ok()),
                older: device.schema < mine,
                up_to_date: device.read.get(me).copied().unwrap_or(0) >= my_seq,
                device: device.clone(),
            })
        })
        .collect()
}
