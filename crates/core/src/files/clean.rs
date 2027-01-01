//! Deleting in Bagel clears the organised folder too (owner, 9 December 2026): a removed course
//! or empty term takes its folder to the Trash, and a removed link or Library item takes its file
//! when that file sits inside a course folder. Always the system Trash / Recycle Bin, so a
//! mistake can be undone there (a course can also go without its folder: `courses::remove_course`,
//! owner, 31 December 2026); never anything outside the organised course folders, and never a
//! file or folder something else in Bagel still uses. When the Trash refuses, nothing is removed.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rusqlite::{Connection, OptionalExtension};

use super::bin::trash;
use super::{Folder, root};
use crate::{Error, Result, courses, library, links};

/// Where every link and Library file is, read once: to ask about many files, off the UI thread.
pub struct Uses {
    /// The organised folder of every course that has one.
    courses: Vec<Place>,
    all: Vec<Use>,
}

/// A path, and where it really is once that is asked: one file can be reached by two paths.
struct Place {
    path: PathBuf,
    real: OnceLock<PathBuf>,
}

impl Place {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            real: OnceLock::new(),
        }
    }

    fn real(&self) -> &Path {
        self.real.get_or_init(|| links::real(&self.path))
    }

    /// Whether `other` is this, or in it.
    fn holds(&self, other: &Self) -> bool {
        links::strip_base(&self.path, &other.path).is_some()
            || links::strip_base(self.real(), other.real()).is_some()
    }
}

struct Use {
    /// The link; `None` for a Library file.
    link: Option<i64>,
    /// The course it belongs to, if any.
    course: Option<i64>,
    place: Place,
}

/// Reads every use. A link with a path of its own here counts at both places: other computers
/// open the shared one, and so does this one when its own is gone.
pub fn uses(conn: &Connection) -> Result<Uses> {
    let base = links::base(conn)?.unwrap_or_default();
    let mut st = conn.prepare(
        "SELECT l.id, coalesce(l.course_id, a.course_id), p.path
           FROM (SELECT id, path FROM links UNION ALL SELECT link_id, path FROM link_local_paths) p
           JOIN links l ON l.id = p.id
           LEFT JOIN assessments a ON a.id = l.assessment_id
         UNION ALL
         SELECT NULL, NULL, file_path FROM library_items WHERE file_path IS NOT NULL
         UNION ALL
         SELECT NULL, NULL, value FROM settings WHERE key LIKE 'links.library.%'",
    )?;
    let all = st
        .query_map([], |r| {
            Ok(Use {
                link: r.get(0)?,
                course: r.get(1)?,
                place: Place::new(links::resolve_in(&base, &r.get::<_, String>(2)?)),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut courses = Vec::new();
    if root(conn)?.is_some() {
        for id in super::ids(conn, "SELECT id FROM courses WHERE folder IS NOT NULL")? {
            courses.extend(made_course_dir(conn, id)?.map(Place::new));
        }
    }
    Ok(Uses { courses, all })
}

impl Uses {
    /// Whether `path` is inside a course's organised folder. The user's own folders in the
    /// University folder are not Bagel's to tidy, however deep.
    pub(super) fn in_course_folder(&self, path: &Path) -> bool {
        let path = Place::new(path.to_path_buf());
        self.courses
            .iter()
            .any(|dir| dir.holds(&path) && !path.holds(dir))
    }

    /// Whether removing this link can also move its file to the Trash: a file in a course folder
    /// that no other link, linked folder or Library item uses.
    pub fn takes(&self, link: &links::Link) -> bool {
        link.kind == "file"
            && link.path.is_file()
            && self.in_course_folder(&link.path)
            && !self.has(&link.path, Some(link.id))
    }

    /// Whether anything is linked at or inside `dir`.
    pub(super) fn any_in(&self, dir: &Path) -> bool {
        let dir = Place::new(dir.to_path_buf());
        self.all.iter().any(|u| dir.holds(&u.place))
    }

    /// What is linked at or inside `dir` but isn't there, as a file the drive has yet to bring.
    pub(super) fn missing_in(&self, dir: &Path) -> Vec<PathBuf> {
        let all = self.all.iter().map(|u| &u.place.path);
        all.filter(|p| links::strip_base(dir, p).is_some() && !p.exists())
            .cloned()
            .collect()
    }

    /// Whether anything but the link `except` is this file, or a linked folder it sits in.
    fn has(&self, file: &Path, except: Option<i64>) -> bool {
        let file = Place::new(file.to_path_buf());
        self.all
            .iter()
            .any(|u| (except.is_none() || u.link != except) && u.place.holds(&file))
    }
}

/// The course's folder as already made (no name is chosen for a course that never had one).
pub(super) fn made_course_dir(conn: &Connection, id: i64) -> Result<Option<PathBuf>> {
    let Some(root) = root(conn)? else {
        return Ok(None);
    };
    let names: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT t.folder, c.folder FROM courses c JOIN terms t ON t.id = c.term_id WHERE c.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match names {
        Some((Some(t), Some(c))) => Some(root.join(t).join(c)),
        _ => None,
    })
}

/// Whether another term or course has the same folder, as when one was added on two computers.
pub fn folder_shared(conn: &Connection, which: Folder) -> Result<bool> {
    match which {
        Folder::Term(id) => {
            let list = "SELECT folder FROM terms WHERE folder IS NOT NULL AND id";
            let mine = super::names(conn, &format!("{list} = ?1"), [id])?;
            let rest = super::names(conn, &format!("{list} <> ?1"), [id])?;
            Ok(mine
                .iter()
                .any(|m| rest.iter().any(|r| r.to_lowercase() == m.to_lowercase())))
        }
        Folder::Course(id) => {
            let Some(dir) = made_course_dir(conn, id)? else {
                return Ok(false);
            };
            for other in super::ids(conn, "SELECT id FROM courses WHERE term_id IS NOT NULL")? {
                if other != id
                    && made_course_dir(conn, other)?
                        .is_some_and(|d| links::strip_base(&dir, &d).is_some())
                {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }
}

/// Why a course's folder must stay when the course goes: another course has the same folder, or
/// something outside the course links into it, or to a folder it is in. Or the course has files
/// in it and none is there: the folder is another course's by now (renamed on another computer).
fn folder_in_use(conn: &Connection, id: i64, dir: &Path) -> Result<Option<&'static str>> {
    const USED: Option<&str> = Some("because something else in Bagel uses it");
    if folder_shared(conn, Folder::Course(id))? {
        return Ok(USED);
    }
    let dir = Place::new(dir.to_path_buf());
    let all = uses(conn)?.all;
    let (own, others): (Vec<_>, Vec<_>) = all.iter().partition(|u| u.course == Some(id));
    if others
        .iter()
        .any(|u| dir.holds(&u.place) || u.place.holds(&dir))
    {
        return Ok(USED);
    }
    let mut own = own.iter().filter(|u| dir.holds(&u.place)).peekable();
    let gone = own.peek().is_some() && own.all(|u| !u.place.path.exists());
    Ok(gone
        .then_some("because none of this course's files are in it: it may be another course's now"))
}

/// What to say of a removed course's folder that this computer can't clear away: it doesn't
/// organise the University folder, or its drive isn't there.
fn out_of_reach(conn: &Connection, id: i64) -> Result<Option<String>> {
    let folder: Option<String> = conn
        .query_row(
            "SELECT t.folder || '/' || c.folder FROM courses c JOIN terms t ON t.id = c.term_id WHERE c.id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(match (folder, root(conn)?) {
        (Some(f), None) => Some(format!(
            "Removed. Its folder {f} stays in the University folder; delete it by hand if you don't need it."
        )),
        (Some(f), Some(root)) if !root.is_dir() => Some(format!(
            "Removed. Its folder {f} stays, because the University folder can't be reached."
        )),
        _ => None,
    })
}

/// A course's own folder, when removing the course can take it to the Trash.
pub fn removable_folder(conn: &Connection, id: i64) -> Result<Option<PathBuf>> {
    let Some(dir) = made_course_dir(conn, id)?.filter(|d| d.is_dir()) else {
        return Ok(None);
    };
    Ok(folder_in_use(conn, id, &dir)?.is_none().then_some(dir))
}

/// Removes a course or project (see `courses::remove_course`) and moves a course's organised
/// folder to the Trash. Returns a note when the folder was kept, saying why.
pub fn remove_course(conn: &Connection, id: i64, with_assessments: bool) -> Result<Option<String>> {
    let dir = made_course_dir(conn, id)?.filter(|d| d.exists());
    // refused by courses::remove_course below: the folder must not go first
    let refused = !with_assessments && courses::assessment_count(conn, id)? > 0;
    let mut note = out_of_reach(conn, id)?;
    let mut gone = None;
    if let Some(d) = dir.filter(|_| !refused) {
        if let Some(why) = folder_in_use(conn, id, &d)? {
            note = Some(format!("Removed. Its folder {} stays, {why}.", d.display()));
        } else {
            trash(conn, &d)?;
            gone = Some(d);
        }
    }
    match (courses::remove_course(conn, id, with_assessments), gone) {
        (Ok(()), _) => Ok(note),
        (Err(e), Some(d)) => Err(Error::Rule(format!(
            "The folder {} is in the Trash, but the course is still in Bagel ({e}). Try again, or put the folder back from the Trash.",
            d.display()
        ))),
        (Err(e), None) => Err(e),
    }
}

/// Removes a term (refused while it has courses) and moves its folder to the Trash when no file
/// is left in it (empty subfolders don't count), nothing links into it and no other term has the
/// same one.
pub fn remove_term(conn: &Connection, id: i64) -> Result<()> {
    let folder: Option<String> = conn
        .query_row(
            "SELECT folder FROM terms t WHERE id = ?1
               AND NOT EXISTS (SELECT 1 FROM terms o WHERE o.id <> t.id AND o.folder = t.folder)",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let dir = root(conn)?.zip(folder).map(|(r, f)| r.join(f));
    links::atomic(conn, || {
        courses::remove_term(conn, id)?;
        match dir {
            Some(d) if !has_files(&d) => {
                let place = Place::new(d);
                if uses(conn)?.all.iter().any(|u| place.holds(&u.place)) {
                    return Ok(());
                }
                trash(conn, &place.path)
            }
            _ => Ok(()),
        }
    })
}

/// Whether a folder holds a file. One that can't be read may, so it counts.
pub(super) fn has_files(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        Ok(mut entries) => entries.any(|e| {
            let Ok(e) = e else { return true };
            let p = e.path();
            if p.is_dir() {
                has_files(&p)
            } else {
                // Finder's and Explorer's own leftovers don't count as the user's files
                !matches!(
                    e.file_name().to_str(),
                    Some(".DS_Store" | "desktop.ini" | "Thumbs.db")
                )
            }
        }),
    }
}

/// Removes a link. With `with_file`, a file only this link uses in a course folder goes to the
/// Trash with it.
pub fn remove_link(conn: &Connection, id: i64, with_file: bool) -> Result<()> {
    let l = links::link(conn, id)?;
    let takes = with_file && uses(conn)?.takes(&l);
    links::atomic(conn, || {
        links::remove_link(conn, id)?;
        if takes { trash(conn, &l.path) } else { Ok(()) }
    })
}

/// Deletes a Library item (refused while a `.bib` still has it); its file goes to the Trash when it
/// sits inside a course folder and no link or other item uses it.
pub fn remove_item(conn: &Connection, id: i64) -> Result<()> {
    let file = library::item(conn, id)?.file;
    links::atomic(conn, || {
        library::remove_item(conn, id)?;
        let Some(f) = file.filter(|f| f.is_file()) else {
            return Ok(());
        };
        // the item's own row is gone already
        let uses = uses(conn)?;
        if uses.in_course_folder(&f) && !uses.has(&f, None) {
            trash(conn, &f)
        } else {
            Ok(())
        }
    })
}
