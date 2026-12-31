//! Copies of everything in the sync folder: those a device joins from (`snap/`), and the one each
//! device leaves every week in case all computers are lost (`safe/`).

use std::path::Path;
use std::time::Duration;

use super::{Device, decode, delete, read, write, written};
use crate::Result;
use crate::db::Key;
use crate::sync::now_ms;

const SAFE: &str = "safe/";
/// How often a device leaves a copy of everything.
const SAFE_EVERY: Duration = Duration::from_hours(7 * 24);

/// Every copy left in case all computers are lost, newest last. Nobody joins from these.
pub fn safe_copies(root: &Path) -> Vec<String> {
    let Ok(dir) = std::fs::read_dir(root.join(SAFE)) else {
        return Vec::new();
    };
    let mut out: Vec<String> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name();
            let name = name.to_str()?;
            is_snapshot(&format!("snap/{name}")).then(|| format!("{SAFE}{name}"))
        })
        .collect();
    out.sort();
    out
}

fn safe_of(root: &Path, me: &str) -> Vec<String> {
    let mut all = safe_copies(root);
    all.retain(|n| n.ends_with(&format!("-{me}.snap")));
    all
}

/// Whether this device's copy is a week old, or there is none.
pub fn safe_due(root: &Path, me: &str) -> bool {
    safe_of(root, me).last().is_none_or(|n| {
        let week = u64::try_from(SAFE_EVERY.as_millis()).unwrap_or(u64::MAX);
        now_ms().abs_diff(made(n)) >= week
    })
}

/// Writes this device's copy; the one before goes once the new one is whole.
pub fn put_safe(root: &Path, key: &Key, me: &str, copy: &[u8]) -> Result<()> {
    let before = safe_of(root, me);
    let name = format!("{SAFE}{:012x}-0000-{me}.snap", now_ms());
    write(root, &name, key, copy)?;
    for old in before.iter().filter(|n| **n != name) {
        delete(&root.join(old))?;
    }
    Ok(())
}

/// A device joins within this time of "Add a device".
pub const JOIN_WITHIN: Duration = Duration::from_hours(7 * 24);

pub fn snapshot_name(stamp: &str, me: &str) -> String {
    format!(
        "snap/{}-{me}.snap",
        stamp.split('-').take(2).collect::<Vec<_>>().join("-"),
    )
}

/// `snap/<ms:012x>-<ctr:04x>-<device>.snap`; stray copies have other names.
pub(super) fn is_snapshot(name: &str) -> bool {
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
                let age = Duration::from_millis(now_ms().saturating_sub(made(&name)));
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
