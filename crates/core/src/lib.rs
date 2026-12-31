//! Bagel's data and rules. No GPUI here: everything builds and tests headless.

pub mod backup;
pub mod bibtex;
pub mod calendar;
pub mod courses;
pub mod cv;
pub mod dates;
pub mod db;
pub mod files;
pub mod grades;
pub mod handin;
pub mod icons;
pub mod import;
pub mod latex;
pub mod library;
pub mod links;
pub mod lock;
pub mod next;
pub mod search;
pub mod settings;
pub mod spectrum;
pub mod steps;
pub mod study;
pub mod sync;
pub mod timetable;
pub mod undo;
pub mod update;

use std::path::PathBuf;

pub use rusqlite;

/// An app's data folder: `~/Library/Application Support/<id>`, `%APPDATA%\\<id>`, or
/// `$XDG_DATA_HOME/<id>` (falling back to `~/.local/share/<id>`).
pub fn app_dir(id: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(id))
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library/Application Support")
                .join(id)
        })
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|d| d.join(id))
    }
}

/// For saving a form over a row that may have changed while the form was open: `now` when the form
/// changed it, else what is saved.
pub fn pick<T: Clone + PartialEq>(saved: T, was: &T, now: &T) -> T {
    if was == now { saved } else { now.clone() }
}

/// Every failure `core` reports. `Display` is the plain-language text; `original` keeps the
/// underlying message for the "Original" error toggle.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Rule(String),
    #[error("{}", sql_words(.0))]
    Sql(#[from] rusqlite::Error),
    #[error("{}", io_words(.0))]
    Io(#[from] std::io::Error),
    #[error("Spectrum's project list is in a format Bagel does not know.")]
    Registry(#[from] serde_json::Error),
}

const FULL: &str = "The disk is full. Make room on it, then try again.";

/// Why reading or writing some file failed, and what to do.
fn io_words(e: &std::io::Error) -> String {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::StorageFull | K::QuotaExceeded => FULL.into(),
        K::PermissionDenied => format!(
            "Bagel isn't allowed to use a file or folder ({e}). Check that you may change that folder, then try again."
        ),
        _ => format!("A file could not be read or written ({e})."),
    }
}

/// The same for the data file. Which rule or statement failed says nothing to the user.
fn sql_words(e: &rusqlite::Error) -> &'static str {
    use rusqlite::ErrorCode as C;
    match e.sqlite_error_code() {
        Some(C::DiskFull) => FULL,
        Some(C::CannotOpen) => {
            "The database could not be read or written: a file it needs couldn't be opened. Check that the disk isn't full and that you may change Bagel's data folder."
        }
        Some(C::ReadOnly | C::PermissionDenied) => {
            "Bagel isn't allowed to change its data file. Check that you may change Bagel's data folder."
        }
        _ => "The database could not be read or written.",
    }
}

impl Error {
    /// A file or folder that couldn't be dealt with: which one, why, and what to do. `what` is
    /// the rest of "couldn't be …".
    pub(crate) fn file(path: &std::path::Path, what: &str, e: &std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        let why = match e.kind() {
            K::StorageFull | K::QuotaExceeded => FULL.to_owned(),
            K::PermissionDenied => format!(
                "Bagel isn't allowed to ({e}). Close it if it is open in another app, and check that you may change its folder."
            ),
            K::NotFound => "It isn't there any more, or its drive isn't connected.".to_owned(),
            _ => format!(
                "({e}) Close it if it is open in another app. If it is in a cloud drive, make sure it is downloaded. Then try again."
            ),
        };
        Self::Rule(format!("{} couldn't be {what}. {why}", path.display()))
    }

    /// The underlying message, shown when the user picks "Original".
    pub fn original(&self) -> String {
        match self {
            Self::Rule(s) => s.clone(),
            Self::Sql(e) => e.to_string(),
            Self::Io(e) => e.to_string(),
            Self::Registry(e) => e.to_string(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
