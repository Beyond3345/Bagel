//! Working files: Spectrum projects, notes folders, folders and files, linked where they are and never
//! copied. Paths inside the base folder (a setting) are stored relative to it, so a link still works on a
//! second computer; anything missing shows "not found" with Relink.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::{Error, Result, settings};

mod fresh;
mod paths;
mod places;
mod projects;
mod repair;
mod web;
pub use fresh::*;
use paths::without_parents;
pub use paths::*;
pub use places::means;
pub use projects::follow_projects;
use repair::as_on_disk;
pub use repair::*;
pub use web::*;

pub const KINDS: [&str; 4] = ["spectrum", "notes", "file", "folder"];

/// What a link (or a Library use) belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Course(i64),
    Assessment(i64),
}

impl Owner {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Course(_) => "course or project",
            Self::Assessment(_) => "assessment",
        }
    }

    /// `(course_id, assessment_id)` as the tables store them.
    pub fn ids(self) -> (Option<i64>, Option<i64>) {
        match self {
            Self::Course(id) => (Some(id), None),
            Self::Assessment(id) => (None, Some(id)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub id: i64,
    pub owner: Owner,
    /// One of `KINDS`, or `WEB`.
    pub kind: String,
    /// A web page's address, else absolute, resolved against the base folder when it was stored relative to it.
    pub path: PathBuf,
    pub spectrum_id: Option<String>,
    /// The target is gone: show "Folder not found" (or "File not found") with Relink.
    pub missing: bool,
    /// The user's nickname for it; the folder or file name when `None`.
    pub label: Option<String>,
    pub tags: Vec<String>,
    /// On an assessment's list: the code of the course the link was made on, for "linked from CIVL2101".
    pub from_course: Option<String>,
}

pub(crate) fn base(conn: &Connection) -> Result<Option<PathBuf>> {
    Ok(settings::get(conn, settings::BASE_FOLDER)?.map(PathBuf::from))
}

/// How a path is stored: relative to the base folder ('/'-separated, NFC) when inside it, else
/// absolute. On Windows and macOS the base folder matches whatever the case. A path that isn't
/// valid Unicode is refused rather than stored altered.
pub fn store_path(conn: &Connection, path: &Path) -> Result<String> {
    let text = path.to_str().ok_or_else(|| {
        Error::Rule(format!(
            "Bagel can't store {} because its name has characters that aren't valid text. Rename it and try again.",
            path.display()
        ))
    })?;
    if let Some(base) = base(conn)?
        && let Some(rest) = strip_base(&base, &through(&base, path))
    {
        return Ok(rest.join("/"));
    }
    Ok(nfc(&without_parents(PathBuf::from(text)).to_string_lossy()))
}

/// The components of `path` after `base`, in NFC, or `None` when `path` isn't inside `base`.
pub(crate) fn strip_base(base: &Path, path: &Path) -> Option<Vec<String>> {
    let same = |a: &str, b: &str| {
        if cfg!(any(windows, target_os = "macos")) {
            nfc(a).to_lowercase() == nfc(b).to_lowercase()
        } else {
            nfc(a) == nfc(b)
        }
    };
    let mut parts = path.components();
    for b in base.components() {
        let p = parts.next()?;
        if !same(
            &b.as_os_str().to_string_lossy(),
            &p.as_os_str().to_string_lossy(),
        ) {
            return None;
        }
    }
    let rest: Vec<String> = parts
        .map(|c| nfc(&c.as_os_str().to_string_lossy()))
        .collect();
    Some(rest)
}

pub(crate) fn nfc(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    s.nfc().collect()
}

/// Whether a stored path is absolute on any OS: `/…`, `\\server\…` or `C:\…` / `C:/…`. A link
/// made on Windows must not be read as relative on a Mac, and the other way round.
pub fn is_absolute_anywhere(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with("\\\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'\\' | b'/'))
}

/// A stored path made absolute again. A relative one with no base folder set stays relative (and missing).
pub fn resolve(conn: &Connection, stored: &str) -> Result<PathBuf> {
    Ok(resolve_in(&base(conn)?.unwrap_or_default(), stored))
}

/// `resolve` with the base folder already read, for many paths at once.
pub(crate) fn resolve_in(base: &Path, stored: &str) -> PathBuf {
    if is_web(stored) {
        return PathBuf::from(stored);
    }
    if is_absolute_anywhere(stored) {
        return without_parents(PathBuf::from(stored));
    }
    let mut out = base.to_path_buf();
    out.extend(stored.split('/'));
    as_on_disk(without_parents(out))
}

/// `https:`, `mailto:`, `sms:`...; not the port of `localhost:8080/cv`.
pub(crate) fn has_scheme(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    let named = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    let port = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let dials = ["tel", "sms"]
        .iter()
        .any(|s| scheme.eq_ignore_ascii_case(s));
    named && (dials || port.parse::<u16>().is_err())
}

/// A web address as a browser takes it, or the link is dead: one typed without `https://`, or a bare
/// DOI, gets it. `None` when empty.
pub fn with_scheme(url: &str) -> Option<String> {
    let url = url.trim();
    let doi = match url.get(..4) {
        Some(p) if p.eq_ignore_ascii_case("doi:") => url[4..].trim_start(),
        _ => url,
    };
    if url.is_empty() {
        None
    } else if doi.starts_with("10.") && doi.contains('/') {
        Some(format!("https://doi.org/{doi}"))
    } else if has_scheme(url) {
        Some(url.to_owned())
    } else {
        Some(format!("https://{url}"))
    }
}

fn exists(kind: &str, path: &Path) -> bool {
    if kind == "file" {
        path.is_file()
    } else {
        path.is_dir()
    }
}

fn check_target(kind: &str, path: &Path) -> Result<()> {
    if !KINDS.contains(&kind) {
        return Err(Error::Rule(format!(
            "'{kind}' is not a kind of link Bagel knows. Choose a Spectrum project, notes, a folder or a file."
        )));
    }
    let what = if kind == "file" { "file" } else { "folder" };
    if !path.is_absolute() || !exists(kind, path) {
        return Err(Error::Rule(format!(
            "The {what} {} was not found. Choose it again with Choose {what}.",
            path.display()
        )));
    }
    Ok(())
}

/// Tags with a place of their own on the course page (owner request, 10 December 2026).
pub const GUIDE: &str = "course guide";
pub const NOTES: &str = "course notes";
pub const LECTURES: &str = "lectures";
pub const TUTORIALS: &str = "tutorials";
/// All four.
pub const PLACES: [&str; 4] = [GUIDE, NOTES, LECTURES, TUTORIALS];

pub fn add_link(
    conn: &Connection,
    owner: Owner,
    kind: &str,
    path: &Path,
    spectrum_id: Option<&str>,
) -> Result<i64> {
    let web = kind == WEB;
    let (kind, stored) = if web {
        ("file", web_address(&path.to_string_lossy())?)
    } else {
        check_target(kind, path)?;
        (kind, store_path(conn, path)?)
    };
    let (course, assessment) = owner.ids();
    let taken: i64 = conn.query_row(
        "SELECT count(*) FROM links WHERE course_id IS ?1 AND assessment_id IS ?2 AND path = ?3",
        params![course, assessment, stored],
        |r| r.get(0),
    )?;
    // the same place written another way too: `lectures`, `./Lectures`, `Lectures/`
    let same = |l: &Link| l.kind != WEB && same_place(&l.path, path);
    if taken > 0 || !web && links(conn, owner)?.iter().any(same) {
        return Err(Error::Rule(
            "This is already linked here. Nothing was added.".into(),
        ));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO links (id, course_id, assessment_id, kind, path, spectrum_id) VALUES (?6, ?1, ?2, ?3, ?4, ?5)",
        params![course, assessment, kind, stored, spectrum_id, new_id],
    )
    .map_err(|e| crate::courses::missing(e, owner.word()))?;
    reindex(conn, new_id)?;
    Ok(new_id)
}

/// Sets a link's nickname (`None` or blank shows the file name) and its tags.
pub fn set_label(conn: &Connection, id: i64, label: Option<&str>, tags: &[String]) -> Result<()> {
    let label = label.map(str::trim).filter(|l| !l.is_empty());
    let tags: Vec<&str> = tags
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .collect();
    let tags = (!tags.is_empty()).then(|| tags.join(", "));
    if conn.execute(
        "UPDATE links SET label = ?2, tags = ?3 WHERE id = ?1",
        params![id, label, tags],
    )? == 0
    {
        return Err(Error::Rule("That link no longer exists.".into()));
    }
    reindex(conn, id)
}

/// A link's search text: its nickname, tags and file name.
pub(crate) fn reindex(conn: &Connection, id: i64) -> Result<()> {
    let (label, tags, path): (Option<String>, Option<String>, String) = conn.query_row(
        &format!("SELECT l.label, l.tags, coalesce({LOCAL}, l.path) FROM links l WHERE l.id = ?1"),
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let text = format!(
        "{} {} {}",
        label.unwrap_or_default(),
        tags.unwrap_or_default(),
        file_name(&path)
    );
    crate::search::index(conn, "link", id, text.trim())
}

/// The last part of a stored path; a web address whole.
pub(crate) fn file_name(stored: &str) -> &str {
    if is_web(stored) {
        return stored;
    }
    stored.rsplit(['/', '\\']).next().unwrap_or(stored)
}

/// "python, data" → `["python", "data"]`.
pub fn split_tags(s: Option<&str>) -> Vec<String> {
    s.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Removes the link only; the folder or file is untouched.
pub fn remove_link(conn: &Connection, id: i64) -> Result<()> {
    atomic(conn, || {
        let project_of = projects::assessment_of_project(conn, id)?;
        if conn.execute("DELETE FROM links WHERE id = ?1", [id])? == 0 {
            return Err(Error::Rule("That link no longer exists.".into()));
        }
        project_of.map_or(Ok(()), |a| projects::without_project(conn, a))
    })
}

/// Points a link (usually a missing one) at a new place. With sync on, a place outside the
/// University folder is kept for this device only: another computer has its own path.
pub fn relink(conn: &Connection, id: i64, path: &Path) -> Result<()> {
    let l = link(conn, id)?;
    check_target(&l.kind, path)?;
    let taken = links(conn, l.owner)?
        .iter()
        .any(|o| o.id != id && same_place(&o.path, path));
    if taken {
        return Err(Error::Rule(
            "This is already linked here. Unlink the missing one instead.".into(),
        ));
    }
    let stored = store_path(conn, path)?;
    atomic(conn, || {
        point_at(conn, id, &stored)?;
        // it may be another project now: `follow_projects` learns which
        conn.execute("UPDATE links SET spectrum_id = NULL WHERE id = ?1", [id])?;
        reindex(conn, id)
    })
}

/// Puts a stored path on a link: for this device only when it is one another computer can't use.
fn point_at(conn: &Connection, id: i64, stored: &str) -> Result<()> {
    if is_absolute_anywhere(stored) && crate::sync::is_on(conn)? {
        return set_local_path(conn, id, stored);
    }
    conn.execute(
        "UPDATE links SET path = ?2 WHERE id = ?1",
        params![id, stored],
    )?;
    conn.execute("DELETE FROM link_local_paths WHERE link_id = ?1", [id])?;
    Ok(())
}

pub(crate) fn set_local_path(conn: &Connection, id: i64, path: &str) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO link_local_paths (link_id, path) VALUES (?1, ?2)",
        params![id, path],
    )?;
    Ok(())
}

type RawLink = (
    i64,
    Option<i64>,
    Option<i64>,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Where a link (or a Library file) opens. This device's own path wins while something is there, or while the shared
/// one is missing too.
pub(crate) fn place(
    conn: &Connection,
    kind: &str,
    shared: &str,
    local: Option<&str>,
) -> Result<PathBuf> {
    let shared = resolve(conn, shared)?;
    let Some(local) = local else {
        return Ok(shared);
    };
    let local = resolve(conn, local)?;
    Ok(if !exists(kind, &local) && exists(kind, &shared) {
        shared
    } else {
        local
    })
}

/// Rows of `COLS` and `from_course`, resolved.
fn load(conn: &Connection, sql: &str, arg: i64) -> Result<Vec<Link>> {
    let mut st = conn.prepare(sql)?;
    let rows: Vec<RawLink> = st
        .query_map([arg], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .filter_map(
            |(id, course, assessment, mut kind, stored, spectrum_id, label, tags, local, from)| {
                let owner = match (course, assessment) {
                    (Some(c), _) => Owner::Course(c),
                    (_, Some(a)) => Owner::Assessment(a),
                    _ => return None,
                };
                let web = is_web(&stored);
                if web {
                    WEB.clone_into(&mut kind);
                }
                let local = local.filter(|_| !web);
                Some(
                    place(conn, &kind, &stored, local.as_deref()).map(|path| Link {
                        id,
                        owner,
                        missing: !web && !exists(&kind, &path),
                        kind,
                        path,
                        spectrum_id,
                        label,
                        tags: split_tags(tags.as_deref()),
                        from_course: from,
                    }),
                )
            },
        )
        .collect()
}

/// The path set for a link on this device only (Relink with sync on).
const LOCAL: &str = "(SELECT p.path FROM link_local_paths p WHERE p.link_id = l.id)";
const COLS: &str = "l.id, l.course_id, l.assessment_id, l.kind, l.path, l.spectrum_id, l.label, l.tags, \
     (SELECT p.path FROM link_local_paths p WHERE p.link_id = l.id) AS local";

/// The links made on a course or on an assessment itself.
pub fn links(conn: &Connection, owner: Owner) -> Result<Vec<Link>> {
    let (column, id) = match owner {
        Owner::Course(id) => ("course_id", id),
        Owner::Assessment(id) => ("assessment_id", id),
    };
    load(
        conn,
        &format!("SELECT {COLS}, NULL FROM links l WHERE l.{column} = ?1 ORDER BY l.id"),
        id,
    )
}

/// One link by id (a palette hit).
pub fn link(conn: &Connection, id: i64) -> Result<Link> {
    load(
        conn,
        &format!("SELECT {COLS}, NULL FROM links l WHERE l.id = ?1"),
        id,
    )?
    .pop()
    .ok_or_else(|| Error::Rule("That link no longer exists.".into()))
}

/// What an assessment's Working files card shows: its own links, then every link on its course, each of
/// those carrying the course code it came from.
pub fn assessment_links(conn: &Connection, assessment_id: i64) -> Result<Vec<Link>> {
    load(
        conn,
        &format!(
            "SELECT * FROM (
               SELECT {COLS}, NULL AS from_course FROM links l WHERE l.assessment_id = ?1
               UNION ALL
               SELECT {COLS}, c.code FROM links l JOIN courses c ON c.id = l.course_id
                 JOIN assessments a ON a.course_id = c.id WHERE a.id = ?1)
             ORDER BY from_course IS NOT NULL, id"
        ),
        assessment_id,
    )
}

/// Everything linked to a term's courses and assessments, folders and files, for `by_newest`.
pub fn term_links(conn: &Connection, term_id: i64) -> Result<Vec<Link>> {
    load(
        conn,
        &format!(
            "SELECT {COLS}, NULL FROM links l
               LEFT JOIN courses c ON c.id = l.course_id
               LEFT JOIN assessments a ON a.id = l.assessment_id
               LEFT JOIN courses ac ON ac.id = a.course_id
             WHERE c.term_id = ?1 OR ac.term_id = ?1
                OR (c.term_id IS NULL AND c.archived = 0) OR (ac.term_id IS NULL AND ac.archived = 0)
             ORDER BY l.id"
        ),
        term_id,
    )
}

/// "Continue working": the most recently changed first; empty or missing ones last, web pages
/// not at all. It walks every linked folder, so it belongs off the UI thread.
#[must_use]
pub fn by_newest(links: Vec<Link>) -> Vec<(Link, Option<FileTime>)> {
    let mut out: Vec<(Link, Option<FileTime>)> = links
        .into_iter()
        .filter(|l| l.kind != WEB)
        .map(|l| {
            let newest = if l.missing {
                None
            } else if l.kind == "file" {
                let modified = std::fs::metadata(&l.path).and_then(|m| m.modified()).ok();
                modified.map(|modified| FileTime {
                    path: l.path.clone(),
                    modified,
                })
            } else {
                freshness(&l.path).newest
            };
            (l, newest)
        })
        .collect();
    out.sort_by(|a, b| {
        let time = |x: &(Link, Option<FileTime>)| x.1.as_ref().map(|f| f.modified);
        time(b).cmp(&time(a))
    });
    out
}

#[cfg(test)]
mod tests;
