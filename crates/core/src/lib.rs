//! Bagel's data and rules. No GPUI here: everything builds and tests headless.

pub mod calendar;
pub mod courses;
pub mod dates;
pub mod db;
pub mod grades;
pub mod import;
pub mod latex;
pub mod next;
pub mod search;
pub mod spectrum;

/// Every failure `core` reports. `Display` is the plain-language text; `original` keeps the
/// underlying message for the "Original" error toggle.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Rule(String),
    #[error("The database could not be read or written.")]
    Sql(#[from] rusqlite::Error),
    #[error("A file could not be read or written.")]
    Io(#[from] std::io::Error),
    #[error("Spectrum's project list is in a format Bagel does not know.")]
    Registry(#[from] serde_json::Error),
}

impl Error {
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
