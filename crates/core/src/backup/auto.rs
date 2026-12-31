//! Automatic backups: when one is due, and which older ones go.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Datelike as _, NaiveDate, NaiveDateTime};
use rusqlite::Connection;

use super::{HALF, Job, default_folder, lock_beside, stamp};
use crate::db::{self, Key};
use crate::{Result, lock, settings};

/// Automatic backups kept, besides the last one of each of the `MONTHS` before; older ones are
/// deleted (owner, 31 December 2026: a loss noticed late was in all of the last five).
pub const KEEP: usize = 5;
pub const MONTHS: i32 = 6;
pub(super) const NAME: &str = "Bagel-auto-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Every {
    Off,
    Daily,
    Weekly,
}

pub fn every(conn: &Connection) -> Result<Every> {
    Ok(
        match settings::get(conn, settings::AUTO_BACKUP)?.as_deref() {
            Some("off") => Every::Off,
            Some("daily") => Every::Daily,
            _ => Every::Weekly,
        },
    )
}

pub fn set_every(conn: &Connection, every: Every) -> Result<()> {
    let word = match every {
        Every::Off => "off",
        Every::Daily => "daily",
        Every::Weekly => "weekly",
    };
    if every == Every::Off {
        settings::set(conn, settings::AUTO_BACKUP_ERROR, None)?;
    }
    settings::set(conn, settings::AUTO_BACKUP, Some(word))
}

/// Whether a backup is due, counted in days so that opening Bagel a little earlier than
/// yesterday still makes today's. `last` is the last backup of any kind.
fn is_due(every: Every, last: Option<&str>, today: NaiveDate) -> bool {
    let days = match every {
        Every::Off => return false,
        Every::Daily => 1,
        Every::Weekly => 7,
    };
    let last = last.and_then(|l| NaiveDateTime::parse_from_str(l, "%Y-%m-%dT%H:%M").ok());
    // a date in the future means the clock was wrong
    last.is_none_or(|l| l.date() > today || (today - l.date()).num_days() >= days)
}

/// Starts a backup when one is due. Nothing is due while there is nothing to lose. `key` is the
/// one the data is open with.
pub fn start(conn: &Connection, db_path: &Path, key: Option<&Key>) -> Result<Option<Job>> {
    let last = settings::get(conn, settings::LAST_BACKUP)?;
    if !is_due(
        every(conn)?,
        last.as_deref(),
        chrono::Local::now().date_naive(),
    ) {
        return Ok(None);
    }
    let any: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM terms) OR EXISTS (SELECT 1 FROM courses)
             OR EXISTS (SELECT 1 FROM library_items) OR EXISTS (SELECT 1 FROM cv_entries)
             OR EXISTS (SELECT 1 FROM people)",
        [],
        |r| r.get(0),
    )?;
    if !any {
        return Ok(None);
    }
    crate::sync::forget_old_removals(conn)?;
    crate::undo::forget_old(conn)?;
    // it needs room for a second copy; without it the backup is only larger
    let _ = db::compact_if_worth_it(conn, db_path, key);
    let dir = db_path.parent().unwrap_or(Path::new("."));
    let folder = settings::get(conn, settings::BACKUP_FOLDER)?
        .map_or_else(|| default_folder(dir), PathBuf::from);
    let prefix = format!("{NAME}{}-", tag(conn)?);
    Job::new(conn, db_path, folder, key, Some(prefix)).map(Some)
}

fn tag(conn: &Connection) -> Result<String> {
    if let Some(t) = settings::get(conn, settings::AUTO_BACKUP_TAG)?.filter(|t| t.len() == 4) {
        return Ok(t);
    }
    let mut b = [0u8; 2];
    lock::random(&mut b)?;
    let t = format!("{:04x}", u16::from_be_bytes(b));
    settings::set(conn, settings::AUTO_BACKUP_TAG, Some(&t))?;
    Ok(t)
}

/// Whether `folder` has an automatic backup of this data from today.
pub(super) fn made_today(folder: &Path, prefix: &str) -> bool {
    let today = chrono::Local::now().format("%Y-%m-%d");
    fs::read_dir(folder).is_ok_and(|mut entries| {
        entries.any(|e| {
            let start = format!("{prefix}{today}-");
            e.is_ok_and(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with(&start) && name.ends_with(".db")
            })
        })
    })
}

/// Only files with exactly the name an automatic backup of this data gets are deleted, and the
/// half-made ones left by quitting during a copy. One that can't be is tried again after the next
/// backup. `new` always stays.
pub(super) fn prune(folder: &Path, prefix: &str, new: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let now = chrono::Local::now().naive_local();
    let mut mine = Vec::new();
    for e in entries.flatten().filter(|e| e.path() != new) {
        let Ok(name) = e.file_name().into_string() else {
            continue;
        };
        let Some(rest) = name.strip_prefix(prefix) else {
            continue;
        };
        if rest.strip_suffix(HALF).and_then(stamp).is_some() {
            let _ = fs::remove_file(e.path());
        } else if let Some(at) = rest.strip_suffix(".db").and_then(stamp) {
            mine.push((at, e.path()));
        }
    }
    // a date in the future means the clock was wrong: those go first
    mine.sort_by_key(|(at, _)| std::cmp::Reverse((*at <= now, *at)));
    let month = |at: NaiveDateTime| at.year() * 12 + at.month0().cast_signed();
    let mut months = vec![month(now)];
    for (i, (at, old)) in mine.into_iter().enumerate() {
        let last_of_month = at <= now && !months.contains(&month(at));
        months.push(month(at));
        if i < KEEP - 1 || (last_of_month && month(now) - month(at) <= MONTHS) {
            continue;
        }
        if fs::remove_file(&old).is_ok() {
            let _ = fs::remove_file(lock_beside(&old));
        }
    }
}

/// Notes that a backup worked, of whichever kind.
pub(super) fn made_one(conn: &Connection) -> Result<()> {
    // as `is_due` and Settings › Backup read it
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string();
    settings::set(conn, settings::LAST_BACKUP, Some(&now))?;
    settings::set(conn, settings::AUTO_BACKUP_ERROR, None)
}

/// Records how it went, for Settings › Backup and for when the next one is due.
pub fn finish(conn: &Connection, result: &Result<PathBuf>) -> Result<()> {
    match result {
        Ok(_) => made_one(conn),
        Err(e) => settings::set(conn, settings::AUTO_BACKUP_ERROR, Some(&e.to_string())),
    }
}
