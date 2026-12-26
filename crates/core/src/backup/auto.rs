//! Automatic backups: when Bagel opens and one is due, a snapshot is taken at once beside the
//! database (quick, on the same disk) and copied to the backup folder off the UI thread.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::Connection;

use super::{STAMP, default_folder, lock_beside, now_text, ready_to_copy, stamp, write_copy};
use crate::{Error, Result, db, lock, settings};

/// Automatic backups kept; older ones are deleted.
pub const KEEP: usize = 5;
/// The snapshot's suffix on `bagel.db`.
pub(super) const SNAPSHOT: &str = "snapshot";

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

/// A snapshot on its way to the backup folder.
#[derive(Debug)]
pub struct Job {
    snapshot: PathBuf,
    lock_file: Option<Vec<u8>>,
    folder: PathBuf,
    /// The person chose the folder, so it has to be there already.
    chosen: bool,
    /// `Bagel-auto-<tag>-`.
    prefix: String,
}

/// Takes the snapshot when a backup is due. Nothing is due while there is no term to back up.
pub fn start(conn: &Connection, db_path: &Path) -> Result<Option<Job>> {
    let last = settings::get(conn, settings::LAST_BACKUP)?;
    if !is_due(
        every(conn)?,
        last.as_deref(),
        chrono::Local::now().date_naive(),
    ) {
        return Ok(None);
    }
    let terms: i64 = conn.query_row("SELECT count(*) FROM terms", [], |r| r.get(0))?;
    if terms == 0 {
        return Ok(None);
    }
    // five backups of damaged data would push out every good one
    // ponytail: reads the whole file on the UI thread, like the copy below; on the snapshot in
    // `Job::copy` (with the key) if large data makes it slow
    if !db::is_whole(conn)? {
        return Err(Error::Rule(
            "Your data file is damaged, so it was not backed up and your earlier backups are kept. Restore one of them in Settings › Backup."
                .into(),
        ));
    }
    let dir = db_path.parent().unwrap_or(Path::new("."));
    let chosen = settings::get(conn, settings::BACKUP_FOLDER)?.map(PathBuf::from);
    let prefix = format!("Bagel-auto-{}-", tag(conn)?);
    ready_to_copy(conn)?;
    let lock_file = lock::lock_path(dir);
    let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
    let job = Job {
        snapshot: db::sibling(db_path, SNAPSHOT),
        lock_file: lock_file.transpose()?,
        chosen: chosen.is_some(),
        folder: chosen.unwrap_or_else(|| default_folder(dir)),
        prefix,
    };
    fs::copy(db_path, &job.snapshot).inspect_err(|_| {
        let _ = fs::remove_file(&job.snapshot);
    })?;
    Ok(Some(job))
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

impl Job {
    /// Copies the snapshot to the backup folder and deletes automatic backups past [`KEEP`].
    /// Slow on a network drive: run it off the UI thread, then call [`finish`].
    pub fn run(self) -> Result<PathBuf> {
        let r = self.copy();
        let _ = fs::remove_file(&self.snapshot);
        r
    }

    fn copy(&self) -> Result<PathBuf> {
        if self.chosen && !self.folder.is_dir() {
            return Err(Error::Rule(format!(
                "The backup folder {} isn't there. Reconnect it, or choose another folder in \
                 Settings › Backup.",
                self.folder.display()
            )));
        }
        fs::create_dir_all(&self.folder)?;
        let name = format!("{}{}.db", self.prefix, chrono::Local::now().format(STAMP));
        let target = self.folder.join(name);
        write_copy(&self.snapshot, self.lock_file.as_deref(), &target)?;
        self.prune(&target);
        Ok(target)
    }

    /// Only files with exactly the name an automatic backup of this data gets are deleted. One
    /// that can't be is tried again after the next backup. `new` always stays.
    fn prune(&self, new: &Path) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let now = chrono::Local::now().naive_local();
        let mut mine: Vec<_> = entries
            .flatten()
            .filter(|e| e.path() != new)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let at = stamp(name.strip_prefix(&self.prefix)?.strip_suffix(".db")?)?;
                Some((at, e.path()))
            })
            .collect();
        // a date in the future means the clock was wrong: those go first
        mine.sort_by_key(|(at, _)| std::cmp::Reverse((*at <= now, *at)));
        for (_, old) in mine.into_iter().skip(KEEP - 1) {
            if fs::remove_file(&old).is_ok() {
                let _ = fs::remove_file(lock_beside(&old));
            }
        }
    }
}

/// Records how it went, for Settings › Backup and for when the next one is due.
pub fn finish(conn: &Connection, result: &Result<PathBuf>) -> Result<()> {
    match result {
        Ok(_) => {
            settings::set(conn, settings::LAST_BACKUP, Some(&now_text()))?;
            settings::set(conn, settings::AUTO_BACKUP_ERROR, None)
        }
        Err(e) => settings::set(conn, settings::AUTO_BACKUP_ERROR, Some(&e.to_string())),
    }
}
