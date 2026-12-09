//! The sync folder, `<folder>/.bagelSync`, carried by the user's own sync drive:
//!
//! ```text
//! bagel-sync.json              plain: {format, vault, check}  (check = "" sealed with the key)
//! devices/<device>.json        sealed: name, joined, seen, schema, how far it has read each peer
//! log/<device>/<seq:08>.ops    sealed: one batch of changes, never changed after writing
//! snap/<hlc>-<device>.snap     sealed: everything, for a device joining
//! ```
//!
//! Every file is sealed with XChaCha20-Poly1305 under the sync key, its relative name bound in as
//! associated data. A device writes and deletes only files with its own id in the name (Remove
//! device is the one exception), so sync drives never make conflict copies; readers skip names
//! they don't expect (`3 (1).ops`, `x-DESKTOP-1.ops`) and files that don't open yet.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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

/// Writes `<root>/<name>` whole or not at all (a `.tmp` beside it, then a rename).
pub fn write(root: &Path, name: &str, key: &Key, plain: &[u8]) -> Result<()> {
    let path = root.join(name);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, seal(key, name, plain)?)?;
    std::fs::rename(&tmp, &path)?;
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

const MARKER: &str = "bagel-sync.json";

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
        .ok_or_else(|| Error::Rule("That sync code doesn't match this sync folder.".into()))?;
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

/// Every registered device that opens with the key.
pub fn devices(root: &Path, key: &Key) -> Vec<Device> {
    let Ok(dir) = std::fs::read_dir(root.join("devices")) else {
        return Vec::new();
    };
    let mut out: Vec<Device> = dir
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            let id = file.strip_suffix(".json").filter(|s| is_device_id(s))?;
            let bytes = read(root, &device_name(id), key)?;
            serde_json::from_slice(&bytes).ok()
        })
        .collect();
    out.sort_by(|a, b| a.joined.cmp(&b.joined));
    out
}

/// Remove device: its entry goes, so it no longer holds back deleting what everyone has read.
pub fn remove_device(root: &Path, id: &str) -> Result<()> {
    match std::fs::remove_file(root.join(device_name(id))) {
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

/// Deletes this device's batches up to `upto` (every registered device has read them).
pub fn prune(root: &Path, me: &str, upto: u64) -> Result<usize> {
    let Ok(dir) = std::fs::read_dir(root.join("log").join(me)) else {
        return Ok(0);
    };
    let mut n = 0;
    for e in dir.flatten() {
        let name = e.file_name();
        let seq = name
            .to_str()
            .and_then(|s| s.strip_suffix(".ops"))
            .and_then(|s| s.parse::<u64>().ok());
        if seq.is_some_and(|s| s <= upto) {
            std::fs::remove_file(e.path())?;
            n += 1;
        }
    }
    Ok(n)
}

// ---- snapshots

/// The newest snapshot's name, if any.
pub fn latest_snapshot(root: &Path) -> Option<String> {
    let dir = std::fs::read_dir(root.join("snap")).ok()?;
    dir.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| Path::new(n).extension().is_some_and(|x| x == "snap") && !n.contains(' '))
        .max()
        .map(|n| format!("snap/{n}"))
}

/// Deletes this device's snapshots older than seven days (a device joins within that time).
pub fn prune_snapshots(root: &Path, me: &str) -> Result<()> {
    let Ok(dir) = std::fs::read_dir(root.join("snap")) else {
        return Ok(());
    };
    let week = std::time::Duration::from_hours(7 * 24);
    for e in dir.flatten() {
        let mine = e
            .file_name()
            .to_str()
            .is_some_and(|n| n.ends_with(&format!("-{me}.snap")));
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > week);
        if mine && old {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}
