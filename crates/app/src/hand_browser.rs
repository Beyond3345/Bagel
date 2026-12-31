//! The hand-in window: a small browser whose "choose file" button can only give one file.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{close, forget_sign_ins, is_open, minimise, open, uploading, zoom};

/// Only macOS has the window. `false` tells the caller to use the system browser.
#[cfg(not(target_os = "macos"))]
pub fn open(_url: &str, _file: &std::path::Path, _title: &str) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn close() {}

#[cfg(not(target_os = "macos"))]
pub fn is_open() -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn uploading() -> bool {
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
