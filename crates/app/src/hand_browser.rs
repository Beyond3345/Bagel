//! The hand-in window: a small browser whose "choose file" button can only give the files chosen in
//! Bagel.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{close, forget_sign_ins, is_open, keep_page, minimise, open, taken, uploading, zoom};

/// Saves the page on screen, given as a PDF, or says why it can't.
pub type Keep = Box<dyn Fn(&[u8]) -> Result<(), String>>;

/// Only macOS has the window. `false` tells the caller to use the system browser.
#[cfg(not(target_os = "macos"))]
pub fn open(_url: &str, _files: &[std::path::PathBuf], _title: &str, _keep: Keep) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub fn close() {}

#[cfg(not(target_os = "macos"))]
pub fn keep_page() {}

#[cfg(not(target_os = "macos"))]
pub fn taken(_file: &std::path::Path) -> bool {
    false
}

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
