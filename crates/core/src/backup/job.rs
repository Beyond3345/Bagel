//! One backup being made: a snapshot is taken at once beside the database (quick, on the same
//! disk), then checked and copied to the backup folder off the UI thread.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::auto::{made_today, prune};
use super::{STAMP, default_folder, free_name, ready_to_copy, write_copy};
use crate::db::{self, Key};
use crate::{Error, Result, lock};

/// The snapshot's suffix on `bagel.db`.
pub(super) const SNAPSHOT: &str = "snapshot";

/// A snapshot on its way to the backup folder.
pub struct Job {
    snapshot: PathBuf,
    key: Option<Key>,
    lock_file: Option<Vec<u8>>,
    folder: PathBuf,
    /// Bagel's own backup folder, which may be made. One the person chose has to be there: made
    /// again, it would only look like the cloud folder or drive that is away.
    own: PathBuf,
    /// `Bagel-auto-<tag>-` for an automatic backup.
    auto: Option<String>,
}

impl Job {
    pub(super) fn new(
        conn: &Connection,
        db_path: &Path,
        folder: PathBuf,
        key: Option<&Key>,
        auto: Option<String>,
    ) -> Result<Self> {
        ready_to_copy(conn)?;
        let dir = db_path.parent().unwrap_or(Path::new("."));
        let lock_file = lock::lock_path(dir);
        let lock_file = lock_file.exists().then(|| fs::read(&lock_file));
        let job = Self {
            snapshot: db::sibling(db_path, SNAPSHOT),
            key: key.cloned(),
            lock_file: lock_file.transpose()?,
            own: default_folder(dir),
            folder,
            auto,
        };
        fs::copy(db_path, &job.snapshot).inspect_err(|_| {
            let _ = fs::remove_file(&job.snapshot);
        })?;
        Ok(job)
    }

    /// Checks the snapshot and copies it to the backup folder; an automatic backup also deletes
    /// the ones no longer kept, and while the chosen folder is away it leaves one copy a day in
    /// Bagel's own. That is still an error, so the chosen folder gets its backup once it is back.
    /// Slow on a network drive: run it off the UI thread.
    pub fn run(self) -> Result<PathBuf> {
        let r = self.copy();
        let _ = fs::remove_file(&self.snapshot);
        r
    }

    fn copy(&self) -> Result<PathBuf> {
        // five backups of damaged data would push out every good one
        if !db::file_is_whole(&self.snapshot, self.key.as_ref())? {
            return Err(Error::Rule(
                "Your data file is damaged, so it was not backed up and your earlier backups are kept. Restore one of them in Settings › Backup."
                    .into(),
            ));
        }
        self.put_in(&self.folder).map_err(|e| match &self.auto {
            Some(prefix)
                if self.folder != self.own
                    && (made_today(&self.own, prefix) || self.put_in(&self.own).is_ok()) =>
            {
                Error::Rule(format!(
                    "{e} Until then Bagel keeps a copy a day on this computer."
                ))
            }
            _ => e,
        })
    }

    fn put_in(&self, folder: &Path) -> Result<PathBuf> {
        if folder != self.own && !folder.is_dir() {
            return Err(Error::Rule(format!(
                "The backup folder {} isn't there. Reconnect it, or choose another folder in \
                 Settings › Backup.",
                folder.display()
            )));
        }
        fs::create_dir_all(folder)?;
        let target = match &self.auto {
            Some(prefix) => {
                let name = format!("{prefix}{}.db", chrono::Local::now().format(STAMP));
                folder.join(name)
            }
            None => free_name(folder, "Bagel-"),
        };
        write_copy(&self.snapshot, self.lock_file.as_deref(), &target)?;
        if let Some(prefix) = &self.auto {
            prune(folder, prefix, &target);
        }
        Ok(target)
    }
}
