//! Working files: Spectrum projects, notes folders, folders and files, linked where they are and never
//! copied. Paths inside the base folder (a setting) are stored relative to it, so a link still works on a
//! second computer; anything missing shows "not found" with Relink.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::{Connection, params};

use crate::{Error, Result, settings};

pub const KINDS: [&str; 4] = ["spectrum", "notes", "file", "folder"];

/// What a link (or a Library use) belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Course(i64),
    Assessment(i64),
}

impl Owner {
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
    pub kind: String,
    /// Absolute, resolved against the base folder when it was stored relative to it.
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

fn base(conn: &Connection) -> Result<Option<PathBuf>> {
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
        && let Some(rest) = strip_base(&base, path)
    {
        return Ok(rest.join("/"));
    }
    Ok(nfc(text))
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
    if is_absolute_anywhere(stored) {
        return Ok(PathBuf::from(stored));
    }
    let mut out = base(conn)?.unwrap_or_default();
    out.extend(stored.split('/'));
    Ok(out)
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

pub fn add_link(
    conn: &Connection,
    owner: Owner,
    kind: &str,
    path: &Path,
    spectrum_id: Option<&str>,
) -> Result<i64> {
    check_target(kind, path)?;
    let stored = store_path(conn, path)?;
    let (course, assessment) = owner.ids();
    let taken: i64 = conn.query_row(
        "SELECT count(*) FROM links WHERE course_id IS ?1 AND assessment_id IS ?2 AND path = ?3",
        params![course, assessment, stored],
        |r| r.get(0),
    )?;
    if taken > 0 {
        return Err(Error::Rule(
            "This is already linked here. Nothing was added.".into(),
        ));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO links (id, course_id, assessment_id, kind, path, spectrum_id) VALUES (?6, ?1, ?2, ?3, ?4, ?5)",
        params![course, assessment, kind, stored, spectrum_id, new_id],
    )?;
    let id = new_id;
    crate::search::index(conn, "link", id, file_name(&stored))?;
    Ok(id)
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
    let stored: String =
        conn.query_row("SELECT path FROM links WHERE id = ?1", [id], |r| r.get(0))?;
    let text = format!(
        "{} {} {}",
        label.unwrap_or_default(),
        tags.unwrap_or_default(),
        file_name(&stored)
    );
    crate::search::index(conn, "link", id, text.trim())
}

fn file_name(stored: &str) -> &str {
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
    if conn.execute("DELETE FROM links WHERE id = ?1", [id])? == 0 {
        return Err(Error::Rule("That link no longer exists.".into()));
    }
    conn.execute(
        "DELETE FROM search_index WHERE area = 'link' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

/// Points a link (usually a missing one) at a new place.
pub fn relink(conn: &Connection, id: i64, path: &Path) -> Result<()> {
    let kind: String = conn
        .query_row("SELECT kind FROM links WHERE id = ?1", [id], |r| r.get(0))
        .map_err(|_| Error::Rule("That link no longer exists.".into()))?;
    check_target(&kind, path)?;
    conn.execute(
        "UPDATE links SET path = ?2 WHERE id = ?1",
        params![id, store_path(conn, path)?],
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
);

/// Rows of `id, course_id, assessment_id, kind, path, spectrum_id, label, tags, from_course`, resolved.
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
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .filter_map(
            |(id, course, assessment, kind, stored, spectrum_id, label, tags, from)| {
                let owner = match (course, assessment) {
                    (Some(c), _) => Owner::Course(c),
                    (_, Some(a)) => Owner::Assessment(a),
                    _ => return None,
                };
                Some(resolve(conn, &stored).map(|path| Link {
                    id,
                    owner,
                    missing: !exists(&kind, &path),
                    kind,
                    path,
                    spectrum_id,
                    label,
                    tags: split_tags(tags.as_deref()),
                    from_course: from,
                }))
            },
        )
        .collect()
}

const COLS: &str =
    "l.id, l.course_id, l.assessment_id, l.kind, l.path, l.spectrum_id, l.label, l.tags";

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

/// What an assessment's Working files card shows: its own links, then every link on its course, each of
/// those carrying the course code it came from.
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

// ---- freshness

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileTime {
    pub path: PathBuf,
    pub modified: SystemTime,
}

/// File times in a linked folder, for "main.tex edited 40 min ago · PDF built 38 min ago".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Freshness {
    /// The newest file of any kind.
    pub newest: Option<FileTime>,
    /// The newest `.tex` or `.typ`.
    pub source: Option<FileTime>,
    /// The newest `.pdf`.
    pub pdf: Option<FileTime>,
}

const JUNK: [&str; 5] = ["node_modules", "target", "build", "dist", "__pycache__"];
// ponytail: a hard cap on entries read, so a huge linked folder never stalls a screen; a background
// walk with a cache if people link whole drives
const WALK_CAP: usize = 5000;

/// Every file under `root` with its modified time: hidden folders and build output skipped, at most
/// `WALK_CAP` entries read, symbolic links not followed. Unreadable entries are left out.
pub fn walk(root: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(dir) = dirs.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            seen += 1;
            if seen > WALK_CAP {
                return out;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !name.starts_with('.')
                    && !JUNK.contains(&name.as_ref())
                    && !name.starts_with("_minted")
                {
                    dirs.push(entry.path());
                }
            } else if kind.is_file()
                && let Ok(modified) = entry.metadata().and_then(|m| m.modified())
            {
                out.push((entry.path(), modified));
            }
        }
    }
    out
}

/// File times for a linked folder, or for one linked file.
pub fn freshness(path: &Path) -> Freshness {
    let files = if path.is_file() {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .map(|m| vec![(path.to_path_buf(), m)])
            .unwrap_or_default()
    } else {
        walk(path)
    };
    let newest = |exts: &[&str]| {
        files
            .iter()
            .filter(|(p, _)| {
                exts.is_empty()
                    || p.extension()
                        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
            })
            .max_by_key(|(_, m)| *m)
            .map(|(p, m)| FileTime {
                path: p.clone(),
                modified: *m,
            })
    };
    Freshness {
        newest: newest(&[]),
        source: newest(&["tex", "typ"]),
        pdf: newest(&["pdf"]),
    }
}

/// "Continue working": everything linked to a term's courses and assessments, folders and files,
/// the most recently changed first; empty or missing ones last.
pub fn continue_working(conn: &Connection, term_id: i64) -> Result<Vec<(Link, Option<FileTime>)>> {
    let links = load(
        conn,
        &format!(
            "SELECT {COLS}, NULL FROM links l
               LEFT JOIN courses c ON c.id = l.course_id
               LEFT JOIN assessments a ON a.id = l.assessment_id
               LEFT JOIN courses ac ON ac.id = a.course_id
             WHERE c.term_id = ?1 OR ac.term_id = ?1
                OR (c.id IS NOT NULL AND c.term_id IS NULL) OR (ac.id IS NOT NULL AND ac.term_id IS NULL)
             ORDER BY l.id"
        ),
        term_id,
    )?;
    let mut out: Vec<(Link, Option<FileTime>)> = links
        .into_iter()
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
    Ok(out)
}

#[cfg(test)]
mod tests;
