//! A new key for the lock, wrapped by the same password and a new recovery key.

use std::path::Path;

use super::{
    LockFile, Secret, lock_path, new_recovery, normalise, owned_by, seal, unwrap, wrap, write,
};
use crate::db::Key;
use crate::{Error, Result};

/// Writes the lock file for the new `key` to `to`, ready for [`super::install`], and returns the
/// new recovery key. `password` has to be the lock's own, not its recovery key.
pub(crate) fn stage_new(
    dir: &Path,
    to: &Path,
    old: &Key,
    key: &Key,
    password: &str,
) -> Result<Secret> {
    let f = owned_by(&lock_path(dir), old)?;
    if unwrap(&f, &f.password, password.as_bytes()).is_none() {
        return Err(Error::Rule(
            "Type your password for this, not the recovery key: the recovery key is replaced."
                .into(),
        ));
    }
    let recovery = new_recovery()?;
    let mut new = LockFile {
        password: wrap(f.m_kib, f.t, f.p, password.as_bytes(), key)?,
        recovery: wrap(f.m_kib, f.t, f.p, normalise(&recovery).as_bytes(), key)?,
        check: seal(key, b"")?,
        encrypted: true,
        // the keychain holds the old key
        touch_id: false,
        ..f
    };
    write(to, &mut new)?;
    Ok(recovery)
}
