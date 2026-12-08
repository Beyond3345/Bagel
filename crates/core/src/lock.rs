//! The lock and the encryption switch, as the plan's "How the lock and encryption work" says.
//!
//! One random 32-byte key is made when the lock is first turned on. It lives in a small JSON
//! file beside the database, wrapped twice: by the password and by the recovery key (each
//! through Argon2id, then XChaCha20-Poly1305). With the Touch ID shortcut on, a copy sits in
//! the system keychain. With encryption on, the same key is the database's `SQLCipher` key, so
//! changing the password never re-encrypts the data. With the lock alone, deleting the file
//! removes the lock.

use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::db::{self, Key};
use crate::{Error, Result};

/// The lock's settings file, kept in the same folder as the database.
pub const LOCK_FILE: &str = "bagel-lock.json";

/// Argon2id cost: 64 MiB, 3 passes (OWASP's guidance). Tests use the minimum so they stay fast;
/// the cost is stored in the file, so either opens with any build.
const COST: (u32, u32, u32) = if cfg!(test) { (8, 1, 1) } else { (65536, 3, 1) };

/// What the Settings rows show. `on == false` means there is no lock file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LockState {
    pub on: bool,
    pub encrypted: bool,
    pub touch_id: bool,
    /// Lock again after this many idle minutes; `None` means never.
    pub idle_minutes: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone)]
struct LockFile {
    version: u32,
    /// Argon2id memory in KiB, passes and lanes.
    m_kib: u32,
    t: u32,
    p: u32,
    password: Wrapped,
    recovery: Wrapped,
    /// An empty message sealed with the key itself: tells whether a key belongs to this file.
    check: String,
    encrypted: bool,
    touch_id: bool,
    idle_minutes: Option<u32>,
}

/// The key sealed under a secret: hex of the salt, and hex of nonce followed by ciphertext.
#[derive(Serialize, Deserialize, Clone)]
struct Wrapped {
    salt: String,
    sealed: String,
}

pub fn lock_path(dir: &Path) -> PathBuf {
    dir.join(LOCK_FILE)
}

pub fn lock_state(dir: &Path) -> Result<LockState> {
    let path = lock_path(dir);
    if !path.exists() {
        return Ok(LockState::default());
    }
    let f = read(&path)?;
    Ok(LockState {
        on: true,
        encrypted: f.encrypted,
        touch_id: f.touch_id,
        idle_minutes: f.idle_minutes,
    })
}

/// Turns the lock on: makes the key, wraps it, and returns the recovery key to show once.
pub fn turn_on_lock(dir: &Path, password: &str) -> Result<Zeroizing<String>> {
    let path = lock_path(dir);
    if path.exists() {
        return Err(Error::Rule(
            "The lock is already on. Use Change password to set a new one.".into(),
        ));
    }
    check_password(password)?;
    let mut key = Key::default();
    random(key.as_mut())?;
    let recovery = new_recovery()?;
    let (m_kib, t, p) = COST;
    let mut f = LockFile {
        version: 1,
        m_kib,
        t,
        p,
        password: wrap(m_kib, t, p, password.as_bytes(), &key)?,
        recovery: wrap(m_kib, t, p, normalise(&recovery).as_bytes(), &key)?,
        check: seal(&key, b"")?,
        encrypted: false,
        touch_id: false,
        idle_minutes: Some(15),
    };
    write(&path, &mut f)?;
    Ok(recovery)
}

pub fn unlock(dir: &Path, password: &str) -> Result<Key> {
    let f = read(&lock_path(dir))?;
    unwrap(&f, &f.password, password.as_bytes()).ok_or_else(|| {
        Error::Rule("That password is not right. Try again, or use your recovery key.".into())
    })
}

pub fn unlock_with_recovery(dir: &Path, recovery: &str) -> Result<Key> {
    let f = read(&lock_path(dir))?;
    unwrap(&f, &f.recovery, normalise(recovery).as_bytes()).ok_or_else(|| {
        Error::Rule(
            "That recovery key is not right. Check it against the one you saved; \
             the dashes and capitals do not matter."
                .into(),
        )
    })
}

/// Unlocks the key of a backup made by [`crate::backup::backup`] with the password, or the
/// recovery key, that was in use when the backup was made. Pass the result to `restore`.
pub fn unlock_backup(backup_file: &Path, secret: &str) -> Result<Key> {
    let path = crate::backup::lock_beside(backup_file);
    if !path.exists() {
        return Err(Error::Rule(format!(
            "The lock file that goes with this backup is missing. Put {} back beside it.",
            path.file_name().unwrap_or_default().to_string_lossy()
        )));
    }
    let f = read(&path)?;
    unwrap(&f, &f.password, secret.as_bytes())
        .or_else(|| unwrap(&f, &f.recovery, normalise(secret).as_bytes()))
        .ok_or_else(|| {
            Error::Rule(
                "That password does not open this backup. Use the password, or the recovery key, \
                 from when the backup was made."
                    .into(),
            )
        })
}

/// Sets a new password. Get `key` from [`unlock`] with the old password, or from
/// [`unlock_with_recovery`] when the password is forgotten.
pub fn change_password(dir: &Path, key: &Key, new_password: &str) -> Result<()> {
    check_password(new_password)?;
    let path = lock_path(dir);
    let mut f = owned_by(&path, key)?;
    f.password = wrap(f.m_kib, f.t, f.p, new_password.as_bytes(), key)?;
    write(&path, &mut f)
}

/// Replaces the recovery key and returns the new one (Settings' "Save recovery key").
/// The old recovery key stops working.
pub fn new_recovery_key(dir: &Path, key: &Key) -> Result<Zeroizing<String>> {
    let path = lock_path(dir);
    let mut f = owned_by(&path, key)?;
    let recovery = new_recovery()?;
    f.recovery = wrap(f.m_kib, f.t, f.p, normalise(&recovery).as_bytes(), key)?;
    write(&path, &mut f)?;
    Ok(recovery)
}

/// Removes the lock, and the keychain copy with it. Refused while encryption is on.
pub fn turn_off_lock(dir: &Path) -> Result<()> {
    let path = lock_path(dir);
    let f = read(&path)?;
    if f.encrypted {
        return Err(Error::Rule(
            "The lock stays on while the data file is encrypted. Turn encryption off first.".into(),
        ));
    }
    if f.touch_id {
        forget_keychain()?;
    }
    std::fs::remove_file(path)?;
    Ok(())
}

pub fn set_idle_minutes(dir: &Path, minutes: Option<u32>) -> Result<()> {
    let path = lock_path(dir);
    let mut f = read(&path)?;
    f.idle_minutes = minutes.filter(|m| *m > 0);
    write(&path, &mut f)
}

/// The Touch ID shortcut: `Some(key)` keeps a copy in the keychain, `None` removes it.
/// The fingerprint prompt itself is the app's job.
pub fn set_touch_id(dir: &Path, key: Option<&Key>) -> Result<()> {
    let path = lock_path(dir);
    let mut f = read(&path)?;
    match key {
        Some(key) => {
            if !matches(&f, key) {
                return Err(wrong_key());
            }
            store_in_keychain(key)?;
        }
        None => forget_keychain()?,
    }
    f.touch_id = key.is_some();
    write(&path, &mut f)
}

/// Encrypts the database at `db_path` with the lock's key. The lock must be on.
pub fn encrypt_db(db_path: &Path, key: &Key) -> Result<()> {
    switch(db_path, key, true)
}

/// Turns the database back into ordinary `SQLite`. The lock stays on.
pub fn decrypt_db(db_path: &Path, key: &Key) -> Result<()> {
    switch(db_path, key, false)
}

fn switch(db_path: &Path, key: &Key, encrypt: bool) -> Result<()> {
    let path = lock_path(db_path.parent().unwrap_or(Path::new(".")));
    if !path.exists() {
        return Err(Error::Rule(
            "Encryption needs the lock. Turn the lock on first.".into(),
        ));
    }
    let mut f = owned_by(&path, key)?;
    if db::is_encrypted(db_path)? != encrypt {
        if encrypt {
            db::set_encryption(db_path, None, Some(key))?;
        } else {
            db::set_encryption(db_path, Some(key), None)?;
        }
    }
    f.encrypted = encrypt;
    write(&path, &mut f)
}

/// Whether `key` is the key of the lock file at `path` (false when there is none).
pub(crate) fn key_fits(path: &Path, key: &Key) -> bool {
    path.exists() && read(path).is_ok_and(|f| matches(&f, key))
}

/// Marks the lock file at `path` as encrypted or not, after a restore.
pub(crate) fn mark_encrypted(path: &Path, encrypted: bool) -> Result<()> {
    let mut f = read(path)?;
    f.encrypted = encrypted;
    write(path, &mut f)
}

/// Installs a backup's lock file at `to`. Its Touch ID flag is cleared: the keychain copy, if
/// any, belongs to the lock being replaced.
pub(crate) fn install(from: &Path, to: &Path) -> Result<()> {
    let mut f = read(from)?;
    if read(to).is_ok_and(|old| old.touch_id) {
        forget_keychain()?;
    }
    f.touch_id = false;
    f.encrypted = true;
    write(to, &mut f)
}

// ---- keychain ----

#[cfg(target_os = "macos")]
const KEYCHAIN: (&str, &str) = ("com.beyond3345.bagel", "database key");

#[cfg(target_os = "macos")]
pub fn store_in_keychain(key: &Key) -> Result<()> {
    security_framework::passwords::set_generic_password(KEYCHAIN.0, KEYCHAIN.1, key.as_ref())
        .map_err(keychain_error)
}

#[cfg(target_os = "macos")]
pub fn key_from_keychain() -> Result<Key> {
    let bytes = Zeroizing::new(
        security_framework::passwords::get_generic_password(KEYCHAIN.0, KEYCHAIN.1)
            .map_err(keychain_error)?,
    );
    let mut key = Key::default();
    if bytes.len() != key.len() {
        return Err(Error::Rule(
            "The keychain copy of the key is damaged. Unlock with your password, then turn \
             Touch ID off and on again."
                .into(),
        ));
    }
    key.copy_from_slice(&bytes);
    Ok(key)
}

/// Removes the keychain copy. Nothing there is not an error.
#[cfg(target_os = "macos")]
pub fn forget_keychain() -> Result<()> {
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound
    match security_framework::passwords::delete_generic_password(KEYCHAIN.0, KEYCHAIN.1) {
        Err(e) if e.code() != NOT_FOUND => Err(keychain_error(e)),
        _ => Ok(()),
    }
}

#[cfg(target_os = "macos")]
fn keychain_error(e: security_framework::base::Error) -> Error {
    Error::Rule(format!(
        "The keychain refused ({e}). Unlock with your password; if this keeps happening, turn \
         Touch ID off and on again."
    ))
}

#[cfg(not(target_os = "macos"))]
pub fn store_in_keychain(_key: &Key) -> Result<()> {
    Err(no_keychain())
}

#[cfg(not(target_os = "macos"))]
pub fn key_from_keychain() -> Result<Key> {
    Err(no_keychain())
}

#[cfg(not(target_os = "macos"))]
pub fn forget_keychain() -> Result<()> {
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn no_keychain() -> Error {
    Error::Rule(
        "The fingerprint shortcut is not available on this system. Use your password.".into(),
    )
}

// ---- the file and the sealing ----

fn read(path: &Path) -> Result<LockFile> {
    let text = std::fs::read_to_string(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            Error::Rule("The lock is off.".into())
        } else {
            e.into()
        }
    })?;
    serde_json::from_str::<LockFile>(&text)
        .ok()
        .filter(|f| f.version == 1)
        .ok_or_else(|| {
            Error::Rule(format!(
                "The lock's settings file ({}) is damaged or from a newer Bagel. Restore it from \
                 a backup; with the lock alone, deleting it removes the lock.",
                path.display()
            ))
        })
}

/// Writes through a temporary file and a rename, so a crash never leaves half a file.
fn write(path: &Path, f: &mut LockFile) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(f)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Reads the file and checks `key` belongs to it.
fn owned_by(path: &Path, key: &Key) -> Result<LockFile> {
    let f = read(path)?;
    if matches(&f, key) {
        Ok(f)
    } else {
        Err(wrong_key())
    }
}

fn matches(f: &LockFile, key: &Key) -> bool {
    open_sealed(key, &f.check).is_some()
}

fn wrong_key() -> Error {
    Error::Rule("That key does not belong to this lock. Unlock again with your password.".into())
}

fn check_password(password: &str) -> Result<()> {
    if password.trim().is_empty() {
        return Err(Error::Rule("Choose a password; it cannot be empty.".into()));
    }
    Ok(())
}

fn wrap(m_kib: u32, t: u32, p: u32, secret: &[u8], key: &Key) -> Result<Wrapped> {
    let mut salt = [0u8; 16];
    random(&mut salt)?;
    let wrapping = derive(m_kib, t, p, secret, &salt)?;
    Ok(Wrapped {
        salt: hex(&salt),
        sealed: seal(&wrapping, key.as_ref())?,
    })
}

fn unwrap(f: &LockFile, w: &Wrapped, secret: &[u8]) -> Option<Key> {
    let wrapping = derive(f.m_kib, f.t, f.p, secret, &unhex(&w.salt)?).ok()?;
    let plain = open_sealed(&wrapping, &w.sealed)?;
    let mut key = Key::default();
    (plain.len() == key.len()).then(|| key.copy_from_slice(&plain))?;
    Some(key)
}

fn derive(m_kib: u32, t: u32, p: u32, secret: &[u8], salt: &[u8]) -> Result<Key> {
    let damaged = |_| Error::Rule("The lock's settings file has settings Bagel cannot use.".into());
    let params = Params::new(m_kib, t, p, Some(32)).map_err(damaged)?;
    let mut out = Key::default();
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret, salt, out.as_mut())
        .map_err(damaged)?;
    Ok(out)
}

/// Hex of a random 24-byte nonce followed by the ciphertext.
fn seal(key: &Key, plain: &[u8]) -> Result<String> {
    let mut nonce = [0u8; 24];
    random(&mut nonce)?;
    let sealed = XChaCha20Poly1305::new(&chacha20poly1305::Key::from(**key))
        .encrypt(&XNonce::from(nonce), plain)
        .map_err(|_| Error::Rule("The key could not be sealed.".into()))?;
    Ok(hex(&nonce) + &hex(&sealed))
}

fn open_sealed(key: &Key, sealed: &str) -> Option<Zeroizing<Vec<u8>>> {
    let bytes = unhex(sealed)?;
    let nonce: [u8; 24] = bytes.get(..24)?.try_into().ok()?;
    XChaCha20Poly1305::new(&chacha20poly1305::Key::from(**key))
        .decrypt(&XNonce::from(nonce), &bytes[24..])
        .ok()
        .map(Zeroizing::new)
}

fn random(buf: &mut [u8]) -> Result<()> {
    getrandom::fill(buf).map_err(|_| {
        Error::Rule("The system's random number source failed. Restart and try again.".into())
    })
}

/// Crockford base32: no I, L, O or U, so it reads aloud and copies by hand without mix-ups.
const BASE32: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 160 random bits as eight groups of four, `7K3M-...`.
fn new_recovery() -> Result<Zeroizing<String>> {
    let mut bytes = Zeroizing::new([0u8; 20]);
    random(bytes.as_mut())?;
    let mut out = Zeroizing::new(String::with_capacity(39));
    for (i, chunk) in bytes.chunks(5).enumerate() {
        let bits = chunk.iter().fold(0u64, |acc, b| acc << 8 | u64::from(*b));
        for j in 0..8 {
            if (i * 8 + j) % 4 == 0 && i + j > 0 {
                out.push('-');
            }
            out.push(char::from(
                BASE32[usize::try_from(bits >> (35 - 5 * j) & 31).unwrap_or(0)],
            ));
        }
    }
    Ok(out)
}

/// Capitals, no dashes or spaces, and the look-alikes I, L and O read as 1, 1 and 0.
fn normalise(recovery: &str) -> Zeroizing<String> {
    Zeroizing::new(
        recovery
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| match c.to_ascii_uppercase() {
                'I' | 'L' => '1',
                'O' => '0',
                c => c,
            })
            .collect(),
    )
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    s.len().is_multiple_of(2).then_some(())?;
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bagel-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn password_recovery_and_change() {
        let dir = temp_dir("lock");
        assert_eq!(lock_state(&dir).unwrap(), LockState::default());
        assert!(turn_on_lock(&dir, "  ").is_err());
        let recovery = turn_on_lock(&dir, "correct horse").unwrap();
        assert_eq!(recovery.len(), 39);
        assert!(recovery.split('-').all(|g| g.len() == 4));
        assert!(turn_on_lock(&dir, "again").is_err(), "turned on twice");
        let state = lock_state(&dir).unwrap();
        assert!(state.on && !state.encrypted && !state.touch_id);
        assert_eq!(state.idle_minutes, Some(15));

        let key = unlock(&dir, "correct horse").unwrap();
        assert!(unlock(&dir, "wrong").is_err());
        let typed = recovery.to_lowercase().replace('-', " ");
        assert_eq!(*unlock_with_recovery(&dir, &typed).unwrap(), *key);
        assert!(unlock_with_recovery(&dir, "0000-0000").is_err());

        change_password(&dir, &key, "battery staple").unwrap();
        assert!(unlock(&dir, "correct horse").is_err());
        assert_eq!(*unlock(&dir, "battery staple").unwrap(), *key);
        assert!(change_password(&dir, &Key::new([1; 32]), "x").is_err());

        let fresh = new_recovery_key(&dir, &key).unwrap();
        assert!(unlock_with_recovery(&dir, &recovery).is_err());
        assert_eq!(*unlock_with_recovery(&dir, &fresh).unwrap(), *key);

        set_idle_minutes(&dir, Some(5)).unwrap();
        assert_eq!(lock_state(&dir).unwrap().idle_minutes, Some(5));
        set_idle_minutes(&dir, None).unwrap();
        assert_eq!(lock_state(&dir).unwrap().idle_minutes, None);

        let text = std::fs::read_to_string(lock_path(&dir)).unwrap();
        assert!(
            !text.contains(&hex(key.as_ref())),
            "key written in the clear"
        );

        turn_off_lock(&dir).unwrap();
        assert!(!lock_state(&dir).unwrap().on);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn encryption_needs_the_lock_and_switches_both_ways() {
        let dir = temp_dir("switch");
        let db_path = dir.join("bagel.db");
        db::open(&db_path, None)
            .unwrap()
            .execute_batch(
                "INSERT INTO terms (year, name) VALUES ('Year 1', 'Term 1'), ('Year 1', 'Term 2');
                 INSERT INTO people (name) VALUES ('Dr Sample');",
            )
            .unwrap();
        let stray = Key::new([3; 32]);
        assert!(
            encrypt_db(&db_path, &stray).is_err(),
            "encrypted with no lock"
        );

        turn_on_lock(&dir, "pw").unwrap();
        let key = unlock(&dir, "pw").unwrap();
        assert!(
            encrypt_db(&db_path, &stray).is_err(),
            "a key from elsewhere"
        );
        encrypt_db(&db_path, &key).unwrap();
        assert!(db::is_encrypted(&db_path).unwrap());
        assert!(lock_state(&dir).unwrap().encrypted);
        assert!(db::open(&db_path, None).is_err());
        let wrong = db::open(&db_path, Some(&stray)).unwrap_err().to_string();
        assert!(wrong.contains("does not open"), "{wrong}");
        let c = db::open(&db_path, Some(&key)).unwrap();
        let n: i64 = c
            .query_row("SELECT count(*) FROM terms", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
        drop(c);
        assert!(turn_off_lock(&dir).is_err(), "lock off while encrypted");

        decrypt_db(&db_path, &key).unwrap();
        assert!(!db::is_encrypted(&db_path).unwrap());
        assert!(!lock_state(&dir).unwrap().encrypted);
        let n: i64 = db::open(&db_path, None)
            .unwrap()
            .query_row("SELECT count(*) FROM people", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        turn_off_lock(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hex_and_recovery_format() {
        assert_eq!(unhex(&hex(&[0, 15, 255])).unwrap(), vec![0, 15, 255]);
        assert!(unhex("abc").is_none());
        assert_eq!(*normalise("ilo0-ab cd"), "1100ABCD");
        let r = new_recovery().unwrap();
        assert!(r.chars().all(|c| c == '-' || BASE32.contains(&(c as u8))));
        assert_eq!(*normalise(&r), r.replace('-', ""));
    }
}
