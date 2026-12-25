//! The Touch ID shortcut's copy of the key, in the system keychain (macOS only).

#[cfg(target_os = "macos")]
use zeroize::Zeroizing;

use crate::db::Key;
use crate::{Error, Result};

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
