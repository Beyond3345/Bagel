//! The sync folder, `<folder>/.bagelSync`, carried by the user's own sync drive:
//!
//! ```text
//! bagel-sync.json              plain: {format, vault, check}  (check = "" sealed with the key)
//! devices/<device>.json        sealed: name, joined, seen, schema, how far it has read each peer
//! devices/<device>.removed     sealed, empty: that device was removed and must join again
//! log/<device>/<seq:08>.ops    sealed: one batch of changes, never changed after writing
//! snap/<hlc>-<device>.snap     sealed: everything, for a device joining
//! ```
//!
//! Every file is sealed with XChaCha20-Poly1305 under the sync key, its relative name bound in as
//! associated data. A device writes only files with its own id in the name (Remove device is the
//! one exception), so sync drives never make conflict copies. It deletes only those too, except
//! what a device that left can't delete itself: its log, once everyone has read it, and copies
//! nobody can join from any more. Readers skip names
//! they don't expect (`3 (1).ops`, `x-DESKTOP-1.ops`) and files that don't open yet.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::db::Key;
use crate::{Error, Result, lock};

pub const DIR: &str = ".bagelSync";
const FORMAT: u32 = 1;

pub fn root(folder: &Path) -> PathBuf {
    folder.join(DIR)
}

fn cipher(key: &Key) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(&chacha20poly1305::Key::from(**key))
}

/// Nonce then ciphertext, with `name` (the path inside `.bagelSync`) as associated data, so a
/// file renamed or moved by hand doesn't open.
pub fn seal(key: &Key, name: &str, plain: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0u8; 24];
    lock::random(&mut nonce)?;
    let body = cipher(key)
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plain,
                aad: name.as_bytes(),
            },
        )
        .map_err(|_| Error::Rule("A sync file couldn't be sealed.".into()))?;
    Ok([nonce.as_slice(), &body].concat())
}

pub fn open(key: &Key, name: &str, sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let nonce: [u8; 24] = sealed.get(..24)?.try_into().ok()?;
    cipher(key)
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &sealed[24..],
                aad: name.as_bytes(),
            },
        )
        .ok()
        .map(Zeroizing::new)
}

/// Writes `<root>/<name>` whole or not at all (a `.tmp` beside it, then a rename), and on the
/// disk by the time it returns: the caller then forgets what it wrote.
pub fn write(root: &Path, name: &str, key: &Key, plain: &[u8]) -> Result<()> {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    const EIO: i32 = 5; // the disk failed
    let path = root.join(name);
    let dir = path.parent().unwrap_or(root);
    std::fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&seal(key, name, plain)?)?;
    // some network drives can't flush, which is no reason to stop syncing; a full or failing one is
    match file.sync_all() {
        Err(e)
            if matches!(e.kind(), StorageFull | QuotaExceeded) || e.raw_os_error() == Some(EIO) =>
        {
            return Err(e.into());
        }
        _ => {}
    }
    drop(file); // Windows doesn't rename an open file
    std::fs::rename(&tmp, &path)?;
    // the new name too, where a folder can be flushed; some network drives refuse, and the file
    // is whole either way
    #[cfg(unix)]
    let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    Ok(())
}

/// A file's contents, or `None` when it's missing or doesn't open (still arriving, or not ours).
pub fn read(root: &Path, name: &str, key: &Key) -> Option<Zeroizing<Vec<u8>>> {
    open(key, name, &std::fs::read(root.join(name)).ok()?)
}

// ---- the sync code: the key, written like the recovery key

/// 256 bits in Crockford base32, groups of four: `7K3M-…` (13 groups).
pub fn code_of(key: &Key) -> Zeroizing<String> {
    let mut bits = 0u32;
    let mut acc = 0u32;
    let mut out = Zeroizing::new(String::with_capacity(64));
    let mut n = 0;
    let mut push = |v: u32, out: &mut String| {
        if n > 0 && n % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(
            lock::BASE32[usize::try_from(v & 31).unwrap_or(0)],
        ));
        n += 1;
    };
    for b in key.iter() {
        acc = (acc << 8) | u32::from(*b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            push(acc >> bits, &mut out);
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        push(acc << (5 - bits), &mut out);
    }
    out
}

pub fn key_of(code: &str) -> Result<Key> {
    let wrong = || {
        Error::Rule(
            "That isn't a sync code. Copy it again from Settings › Sync on the other computer."
                .into(),
        )
    };
    let clean = lock::normalise(code);
    let mut key = Key::default();
    let (mut acc, mut bits, mut i) = (0u32, 0u32, 0usize);
    for c in clean.bytes() {
        let v = lock::BASE32
            .iter()
            .position(|&x| x == c)
            .ok_or_else(wrong)?;
        acc = (acc << 5) | u32::try_from(v).unwrap_or(0);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            *key.get_mut(i).ok_or_else(wrong)? = u8::try_from((acc >> bits) & 0xff).unwrap_or(0);
            i += 1;
            acc &= (1 << bits) - 1;
        }
    }
    if i == 32 { Ok(key) } else { Err(wrong()) }
}

// ---- the folder's marker and the device registry

#[derive(Serialize, Deserialize)]
struct Marker {
    format: u32,
    vault: String,
    check: String,
}

pub const MARKER: &str = "bagel-sync.json";

/// Makes the sync folder for a new key (refused when one is already there).
pub fn create(root: &Path, key: &Key, vault: &str) -> Result<()> {
    if root.join(MARKER).exists() {
        return Err(Error::Rule(
            "This folder already has Bagel sync. Use Join on this computer with the sync code instead.".into(),
        ));
    }
    std::fs::create_dir_all(root)?;
    let check = base64::engine::general_purpose::STANDARD.encode(seal(key, MARKER, b"")?);
    let m = Marker {
        format: FORMAT,
        vault: vault.into(),
        check,
    };
    std::fs::write(
        root.join(MARKER),
        serde_json::to_vec_pretty(&m).unwrap_or_default(),
    )?;
    Ok(())
}

/// Checks the key against the folder: returns the vault id.
pub fn check(root: &Path, key: &Key) -> Result<String> {
    let text = std::fs::read(root.join(MARKER)).map_err(|_| {
        Error::Rule(format!(
            "{} has no Bagel sync folder. Choose the folder the other computer syncs to.",
            root.parent().unwrap_or(root).display()
        ))
    })?;
    let m: Marker = serde_json::from_slice(&text)
        .map_err(|_| Error::Rule("The sync folder's bagel-sync.json is damaged.".into()))?;
    if m.format > FORMAT {
        return Err(Error::Rule(
            "This sync folder was made by a newer Bagel. Update Bagel on this computer.".into(),
        ));
    }
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(m.check)
        .unwrap_or_default();
    open(key, MARKER, &sealed)
        .ok_or_else(|| Error::Rule("The sync code doesn't match this sync folder. If sync was started again on another computer, choose Add a device there, turn sync off here if it is on, and join with the new code.".into()))?;
    Ok(m.vault)
}

/// One device's entry in `devices/`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub joined: String,
    /// Unix milliseconds of its last sync.
    pub seen: u64,
    pub schema: usize,
    /// The highest batch it has written.
    pub seq: u64,
    /// How far it has applied each peer's log.
    pub read: BTreeMap<String, u64>,
    /// The highest batch it has deleted: a device that hasn't read that far can't catch up.
    #[serde(default)]
    pub gone: u64,
    /// The snapshot it joined from, which nobody else can join from any more.
    #[serde(default)]
    pub from: String,
    /// How far the snapshot it made reads each log, while a device may still join from that one:
    /// what comes after is needed, also where the snapshot itself has yet to arrive.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keep: BTreeMap<String, u64>,
}

impl Device {
    /// How far this device needs `id`'s log no more.
    pub fn done_with(&self, id: &str) -> u64 {
        let read = self.read.get(id).copied().unwrap_or_default();
        if self.keep.is_empty() {
            return read;
        }
        // a copy that says nothing of `id` was made before anything of it was read
        read.min(self.keep.get(id).copied().unwrap_or_default())
    }
}

fn device_name(id: &str) -> String {
    format!("devices/{id}.json")
}

pub fn put_device(root: &Path, key: &Key, d: &Device) -> Result<()> {
    write(
        root,
        &device_name(&d.id),
        key,
        &serde_json::to_vec(d).unwrap_or_default(),
    )
}

/// One device's entry, when it's there and opens.
pub fn device(root: &Path, key: &Key, id: &str) -> Option<Device> {
    serde_json::from_slice(&read(root, &device_name(id), key)?).ok()
}

/// The device registry as this computer sees it now.
#[derive(Default)]
pub struct Roster {
    /// Every registered device that opens with the key, in the order they joined.
    pub devices: Vec<Device>,
    /// How long ago each entry that doesn't open was written (still arriving, or damaged).
    pub unreadable: Vec<Duration>,
}

pub fn roster(root: &Path, key: &Key) -> Roster {
    let mut out = Roster::default();
    let Ok(dir) = std::fs::read_dir(root.join("devices")) else {
        // it holds at least this device's entry, so it can't be read just now
        out.unreadable.push(Duration::ZERO);
        return out;
    };
    for e in dir.flatten() {
        let file = e.file_name();
        let id = file.to_str().and_then(|f| f.strip_suffix(".json"));
        let Some(id) = id.filter(|s| is_device_id(s) && !is_removed(root, key, s)) else {
            continue;
        };
        match device(root, key, id) {
            Some(d) => out.devices.push(d),
            None => out.unreadable.push(written(&e.path())),
        }
    }
    out.devices.sort_by(|a, b| a.joined.cmp(&b.joined));
    out
}

/// How long ago a file was written; zero when that can't be told.
fn written(path: &Path) -> Duration {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .unwrap_or_default()
}

fn removed_name(id: &str) -> String {
    format!("devices/{id}.removed")
}

/// Whether another device removed this one.
pub fn is_removed(root: &Path, key: &Key, id: &str) -> bool {
    read(root, &removed_name(id), key).is_some()
}

/// Remove device: leaves a mark that tells the device to stop, then takes its entry away.
pub fn remove_device(root: &Path, key: &Key, id: &str) -> Result<()> {
    write(root, &removed_name(id), key, b"")?;
    leave(root, key, id)
}

/// A device's entry goes, so it no longer holds back deleting what everyone has read; so does
/// the snapshot it joined from, which would hold it back too once nobody counts as its user.
pub fn leave(root: &Path, key: &Key, id: &str) -> Result<()> {
    if let Some(d) = device(root, key, id).filter(|d| is_snapshot(&d.from)) {
        delete(&root.join(&d.from))?;
    }
    delete(&root.join(device_name(id)))
}

fn delete(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

pub fn is_device_id(s: &str) -> bool {
    s.len() == 8
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// ---- batches

/// The first line of a batch or snapshot.
#[derive(Serialize, Deserialize)]
pub struct Header {
    pub v: u32,
    pub schema: usize,
    pub device: String,
    pub seq: u64,
    /// For a snapshot: how far it covers each device's log.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub covers: BTreeMap<String, u64>,
}

pub fn log_name(device: &str, seq: u64) -> String {
    format!("log/{device}/{seq:08}.ops")
}

/// Header and operations as JSON lines.
pub fn encode(h: &Header, ops: &[super::Op]) -> Vec<u8> {
    let mut out = serde_json::to_vec(h).unwrap_or_default();
    for op in ops {
        out.push(b'\n');
        out.extend(serde_json::to_vec(op).unwrap_or_default());
    }
    out
}

pub fn decode(bytes: &[u8]) -> Option<(Header, Vec<super::Op>)> {
    let mut lines = bytes.split(|b| *b == b'\n');
    let h: Header = serde_json::from_slice(lines.next()?).ok()?;
    let ops = lines
        .filter(|l| !l.is_empty())
        .map(serde_json::from_slice)
        .collect::<std::result::Result<_, _>>()
        .ok()?;
    Some((h, ops))
}

/// Peers with a log folder (any well-formed device id other than `me`).
pub fn log_devices(root: &Path, me: &str) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(root.join("log")) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|d| is_device_id(d) && d != me)
        .collect()
}

/// The numbers of the batches in a device's log (whole names only: no stray copies).
fn batches(root: &Path, device: &str) -> Vec<u64> {
    let Ok(dir) = std::fs::read_dir(root.join("log").join(device)) else {
        return Vec::new();
    };
    dir.flatten()
        .filter_map(|e| {
            e.file_name()
                .to_str()?
                .strip_suffix(".ops")?
                .parse::<u64>()
                .ok()
        })
        .collect()
}

/// The highest batch there is from a device.
pub fn last_batch(root: &Path, device: &str) -> u64 {
    batches(root, device).into_iter().max().unwrap_or(0)
}

/// Deletes this device's batches up to `upto` (every registered device has read them).
pub fn prune(root: &Path, me: &str, upto: u64) -> Result<usize> {
    let mut n = 0;
    for seq in batches(root, me).into_iter().filter(|s| *s <= upto) {
        delete(&root.join(log_name(me, seq)))?;
        n += 1;
    }
    Ok(n)
}

// ---- snapshots

/// A device joins within this time of "Add a device".
pub const JOIN_WITHIN: Duration = Duration::from_hours(7 * 24);

pub fn snapshot_name(stamp: &str, me: &str) -> String {
    format!(
        "snap/{}-{me}.snap",
        stamp.split('-').take(2).collect::<Vec<_>>().join("-"),
    )
}

/// `snap/<ms:012x>-<ctr:04x>-<device>.snap`; stray copies have other names.
fn is_snapshot(name: &str) -> bool {
    name.strip_prefix("snap/")
        .and_then(|n| n.strip_suffix(".snap"))
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
}

/// When a snapshot was made, from its name (Unix milliseconds).
pub fn made(name: &str) -> u64 {
    u64::from_str_radix(name.get(5..17).unwrap_or(""), 16).unwrap_or(0)
}

/// Every snapshot's name with its age, newest last.
pub fn snapshots(root: &Path) -> Vec<(String, Duration)> {
    let Ok(dir) = std::fs::read_dir(root.join("snap")) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Duration)> = dir
        .flatten()
        .filter_map(|e| {
            let name = format!("snap/{}", e.file_name().to_str()?);
            is_snapshot(&name).then(|| {
                // a sync drive may give the copy a new date: the time in its name counts too
                let age = Duration::from_millis(super::now_ms().saturating_sub(made(&name)));
                (name, age.max(written(&e.path())))
            })
        })
        .collect();
    out.sort();
    out
}

/// The snapshots a device may still be joining from: recent, and no registered device came from
/// them. Such a device needs every batch written since, so nothing is deleted meanwhile.
pub fn joining(root: &Path, devices: &[Device]) -> Vec<String> {
    snapshots(root)
        .into_iter()
        .filter(|(name, age)| *age < JOIN_WITHIN && devices.iter().all(|d| d.from != *name))
        .map(|(name, _)| name)
        .collect()
}

/// Deletes the snapshots nobody can join from any more, whoever made them: a device that left
/// can't. The newest whole one stays, as it may be all there is once every computer is lost.
pub fn prune_snapshots(root: &Path, key: &Key) -> Result<()> {
    let all = snapshots(root);
    let old = |age: &Duration| *age >= JOIN_WITHIN;
    if all.len() < 2 || !all.iter().any(|(_, age)| old(age)) {
        return Ok(());
    }
    let whole = |name: &str| read(root, name, key).and_then(|b| decode(&b)).is_some();
    let Some(newest) = all.iter().rposition(|(name, _)| whole(name)) else {
        return Ok(());
    };
    for (name, _) in all[..newest].iter().filter(|(_, age)| old(age)) {
        delete(&root.join(name))?;
    }
    Ok(())
}

/// Deletes the log of each device that left, once every one of `devices` (all there are) has read
/// all of it, and a day after it last wrote: its entry may only be late to arrive.
pub fn prune_left(root: &Path, devices: &[Device]) -> Result<()> {
    for id in log_devices(root, "") {
        let last = last_batch(root, &id);
        if last == 0
            || root.join(device_name(&id)).exists()
            || devices
                .iter()
                .any(|d| d.id == id || d.done_with(&id) < last)
            || written(&root.join(log_name(&id, last))) < Duration::from_hours(24)
        {
            continue;
        }
        prune(root, &id, last)?;
        // only when nothing else is in it
        let _ = std::fs::remove_dir(root.join("log").join(&id));
    }
    Ok(())
}
