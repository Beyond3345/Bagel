//! The hand-in window: a small browser whose "choose file" button can only give the files chosen in
//! Bagel.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{close, forget_sign_ins, is_open, minimise, open, taken, zoom};

/// Only macOS has the window. `false` tells the caller to use the system browser.
#[cfg(not(target_os = "macos"))]
pub fn open(_url: &str, _files: &[std::path::PathBuf], _title: &str) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn close() {}

#[cfg(not(target_os = "macos"))]
pub fn taken(_file: &std::path::Path) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn is_open() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn minimise() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn zoom() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn forget_sign_ins() {}
