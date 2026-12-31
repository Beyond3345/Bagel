//! Encrypting the data again under a new key, so that the password and recovery key of an older
//! backup no longer open it.

use std::path::Path;

use super::{INCOMING, recover, staged_lock};
use crate::db::{self, Key};
use crate::{Error, Result, lock};

/// Gives the data at `db_path` a new key, under the lock's own `password`. Returns the key and the
/// new recovery key; the old recovery key stops working, and unlocking by fingerprint is off.
/// Close every connection first. The data and the lock are swapped as in a restore, so [`recover`]
/// finishes or undoes what a crash interrupts.
pub fn renew(db_path: &Path, old: &Key, password: &str) -> Result<(Key, lock::Secret)> {
    let dir = db_path.parent().unwrap_or(Path::new("."));
    recover(dir)?;
    if !db::is_encrypted(db_path)? {
        return Err(Error::Rule("The data file isn't encrypted.".into()));
    }
    let (incoming, staged) = (db::sibling(db_path, INCOMING), staged_lock(dir));
    let prepare = || {
        let mut key = Key::default();
        lock::random(key.as_mut())?;
        db::converted(db_path, Some(old), &incoming, Some(&key))?;
        // only now: a lock file without a database waiting counts as already swapped
        let recovery = lock::stage_new(dir, &staged, old, &key, password)?;
        std::fs::rename(&incoming, db_path)?;
        Ok((key, recovery))
    };
    let new = prepare().inspect_err(|_: &Error| {
        let _ = recover(dir);
    })?;
    lock::install(&staged, &lock::lock_path(dir)).map_err(|_| {
        Error::Rule(
            "The data has a new key, but its lock could not be put in place. Quit Bagel and open \
             it again to finish."
                .into(),
        )
    })?;
    Ok(new)
}
