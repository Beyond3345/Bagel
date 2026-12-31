//! The link of the hand-in page.

use rusqlite::{Connection, params};

use crate::{Error, Result};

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
