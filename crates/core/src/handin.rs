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

use rusqlite::{Connection, params};

use crate::{Error, Result};

mod choose;
mod copies;
pub use choose::*;
pub use copies::*;

/// What an assessment knows about its hand-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandIn {
    pub url: Option<String>,
    /// The first file's name and when they went in (`2026-12-23T14:05`).
    pub handed: Option<(String, String)>,
    /// Every handed-in file's name and SHA-256, the first one first.
    pub files: Vec<(String, String)>,
}

pub fn get(conn: &Connection, id: i64) -> Result<HandIn> {
    Ok(conn.query_row(
        "SELECT submit_url, handed_file, handed_at, handed_sha, handed_files FROM assessments WHERE id = ?1",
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
            })
        },
    )?)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

/// The hand-in page as typed: `https://` is added when left out, anything but https is refused,
/// since the page asks for the university password. A link with a name before the host
/// (`https://moodle.example.edu@elsewhere.com`) only looks like the university's, so it is refused.
pub fn parse_url(text: &str) -> Result<String> {
    let s = text.trim();
    let (scheme, rest) = s
        .split_once("://")
        .filter(|(x, _)| x.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or(("https", s));
    let scheme = scheme.to_ascii_lowercase();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let host = host.to_lowercase();
    let (name, port) = host
        .split_once(':')
        .map_or((host.as_str(), None), |(n, p)| (n, Some(p)));
    // debug builds take a page served on this computer, for testing
    let local = cfg!(debug_assertions) && scheme == "http" && name == "localhost" && port.is_some();
    if scheme == "http" && !local {
        return Err(Error::Rule(
            "This link starts with http://, which is not safe for a password. Copy the https:// link of the hand-in page."
                .into(),
        ));
    }
    let labels: Vec<&str> = name.split('.').collect();
    let real = labels.len() > 1
        && labels
            .iter()
            .all(|l| !l.is_empty() && l.chars().all(|c| c.is_alphanumeric() || c == '-'))
        && labels[labels.len() - 1].starts_with(char::is_alphabetic);
    if !(local || (scheme == "https" && real))
        || port.is_some_and(|p| p.parse::<u16>().is_err())
        || path.contains(|c: char| c.is_whitespace() || c.is_control())
    {
        return Err(Error::Rule(
            "Paste the link of the hand-in page, for example https://moodle.example.edu/mod/assign/view.php?id=1."
                .into(),
        ));
    }
    Ok(format!("{scheme}://{host}{path}"))
}

/// Keeps the hand-in page.
pub fn set_url(conn: &Connection, id: i64, url: &str) -> Result<()> {
    conn.execute(
        "UPDATE assessments SET submit_url = ?2 WHERE id = ?1",
        params![id, url],
    )?;
    Ok(())
}

/// Another assessment handed in on this same page: most likely the wrong link.
pub fn same_page(conn: &Connection, id: i64, url: &str) -> Result<Option<String>> {
    let mut st =
        conn.prepare("SELECT title FROM assessments WHERE submit_url = ?1 AND id <> ?2 LIMIT 1")?;
    Ok(st
        .query_map(params![url, id], |r| r.get(0))?
        .next()
        .transpose()?)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_several;
