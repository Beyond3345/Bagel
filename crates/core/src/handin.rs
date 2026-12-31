//! Handing in an assessment with the right file. Each chosen file is checked against the
//! mistakes that cost people marks (another assessment's file, an old version), then all of them are
//! copied, and nothing else, into a folder of their own. The hand-in browser offers only those
//! copies. Once the student marks them submitted, they are kept as proof of what went in, until
//! newer ones are marked submitted.
//!
//! The copies are plain files even when the database lock is on: a browser has to read them. They
//! stay on this device (backups and sync carry only the names, time and hashes). Removing an assessment
//! leaves its kept copies on disk on purpose: a student's proof is never deleted silently.

use std::path::Path;

use rusqlite::Connection;

use crate::Result;

mod choose;
mod copies;
mod page;
pub use choose::*;
pub use copies::*;
pub use page::{parse_url, same_page, set_url};

/// What an assessment knows about its hand-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandIn {
    pub url: Option<String>,
    /// The first file's name and when they went in (`2026-12-23T14:05`).
    pub handed: Option<(String, String)>,
    /// Every handed-in file's name and SHA-256, the first one first.
    pub files: Vec<(String, String)>,
    /// It was submitted again since, not through Bagel: this is not what went in then.
    pub before: bool,
}

pub fn get(conn: &Connection, id: i64) -> Result<HandIn> {
    Ok(conn.query_row(
        "SELECT submit_url, handed_file, handed_at, handed_sha, handed_files, handed_before FROM assessments WHERE id = ?1",
        [id],
        |r| {
            let first = r.get::<_, Option<String>>(1)?.zip(r.get::<_, Option<String>>(3)?);
            let list = r.get::<_, Option<String>>(4)?;
            // a Bagel that hands in one file leaves an older list beside its own record: the list
            // counts only while it starts with that file
            let list = list
                .and_then(|l| serde_json::from_str::<Vec<(String, String)>>(&l).ok())
                .filter(|l| l.first() == first.as_ref());
            Ok(HandIn {
                url: r.get(0)?,
                handed: r.get::<_, Option<String>>(1)?.zip(r.get(2)?),
                files: list.unwrap_or_else(|| first.into_iter().collect()),
                before: r.get(5)?,
            })
        },
    )?)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_copies;
#[cfg(test)]
mod tests_several;
