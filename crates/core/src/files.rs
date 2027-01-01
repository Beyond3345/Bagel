//! The organised University folder: `<base>/<term>/<course>/<subfolder>`, plain files any computer
//! or phone can open through the user's own sync drive. Bagel makes folders and, only when asked,
//! copies or moves a file into one. Deleting a course, term, link or Library item in Bagel moves
//! what it had inside the organised folder to the Trash (`clean`), so the folder stays tidy;
//! nothing outside the course folders is ever touched.
//! Every name it makes passes `folder_name`, so a folder made on a Mac works on Windows, OneDrive,
//! Dropbox and Synology Drive (rules: docs/sync-plan.md section 4d).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, params};

use crate::links::{self, nfc};
use crate::{Error, Result, settings};

pub const ENGLISH: [&str; 4] = ["Lectures", "Tutorials", "Assignments", "Labs"];
pub const CHINESE: [&str; 4] = ["講義", "習題課", "作業", "實驗"];

/// A Synology encrypted shared folder reportedly allows 143 bytes per name; 80 leaves room.
const MAX_NAME_BYTES: usize = 80;
/// What encrypted drives still take.
const MAX_FILE_BYTES: usize = 143;
/// Windows' 260-character limit (without long paths), less room for a file name.
pub const WARN_PATH: usize = 240;
/// OneDrive's limit for a whole path.
pub const MAX_PATH: usize = 400;

/// `name` made safe for every OS and sync drive: forbidden characters become `-`, Windows device
/// names (`AUX`, `com1.txt`) get a `_`, names sync drives refuse or skip are changed, and the
/// result is at most 80 bytes. Full-width punctuation and every script are kept.
pub fn folder_name(raw: &str) -> String {
    clean(raw, MAX_NAME_BYTES)
}

/// The same for a file, whose name may be longer; one too long is cut before its ending.
fn clean_file(raw: &str) -> String {
    let name = nfc(raw);
    let (stem, ext) = match name.rfind('.') {
        // an ending is short: "Dr. Example's notes on everything" has none
        Some(i) if name.len() > MAX_FILE_BYTES && i > 0 && name.len() - i <= 12 => {
            (&name[..i], &name[i..])
        }
        _ => return clean(&name, MAX_FILE_BYTES),
    };
    let ext = clean(&ext[1..], ext.len());
    format!("{}.{ext}", clean(stem, MAX_FILE_BYTES - ext.len() - 1))
}

fn clean(raw: &str, most: usize) -> String {
    let mut s: String = nfc(raw)
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '"' | '*' | ':' | '<' | '>' | '?' | '/' | '\\' | '|') {
                '-'
            } else {
                c
            }
        })
        .collect();
    while let Some(i) = s.to_ascii_lowercase().find("_vti_") {
        s.replace_range(i..i + 5, "-vti-");
    }
    let mut s = tidy(&s);
    loop {
        let rest = ["~$", "~", ".", "@"].iter().find_map(|p| s.strip_prefix(p));
        match rest {
            Some(r) => s = tidy(r),
            None => break,
        }
    }
    if s.len() > most {
        let mut end = most;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s = tidy(&s[..end]);
    }
    let lower = s.to_lowercase();
    let base_end = s.find('.').unwrap_or(s.len());
    // cut from `s`: a letter can be longer in lower case (İ), so `base_end` may not fit `lower`
    let base = s[..base_end].trim_end().to_lowercase();
    let device = matches!(base.as_str(), "con" | "prn" | "aux" | "nul")
        || ((base.starts_with("com") || base.starts_with("lpt"))
            && base.chars().count() == 4
            && base
                .chars()
                .nth(3)
                .is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if device {
        s.insert(base_end, '_');
    } else if matches!(
        lower.as_str(),
        "desktop.ini" | "thumbs.db" | "#recycle" | "lock"
    ) {
        s.push('_');
    }
    if s.is_empty() { "Folder".into() } else { s }
}

/// Trims spaces at both ends and dots at the end (Windows drops them; OneDrive refuses spaces).
fn tidy(s: &str) -> String {
    s.trim().trim_end_matches(['.', ' ']).trim().to_string()
}

/// The cleaned name when a file's `name` would break a rule, for "Rename so it syncs everywhere?".
pub fn name_problem(name: &str) -> Option<String> {
    let clean = clean_file(name);
    (clean != nfc(name)).then_some(clean)
}

/// A warning for a long path, or an error past OneDrive's limit.
pub fn check_path(path: &Path) -> Result<Option<String>> {
    let n = path.to_string_lossy().chars().count();
    if n > MAX_PATH {
        return Err(Error::Rule(format!(
            "This path is {n} characters long; OneDrive allows {MAX_PATH}. Use shorter folder names."
        )));
    }
    Ok((n > WARN_PATH).then(|| {
        format!(
            "This path is {n} characters long. Windows may not open it unless long paths are on."
        )
    }))
}

pub fn organising(conn: &Connection) -> Result<bool> {
    Ok(settings::get(conn, settings::ORGANISE)?.as_deref() == Some("1"))
}

/// The University folder on this device, when Bagel organises it.
pub fn root(conn: &Connection) -> Result<Option<PathBuf>> {
    if !organising(conn)? {
        return Ok(None);
    }
    Ok(settings::get(conn, settings::BASE_FOLDER)?.map(PathBuf::from))
}

pub fn subfolders(conn: &Connection) -> Result<Vec<String>> {
    Ok(settings::get(conn, settings::SUBFOLDERS)?
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_else(|| ENGLISH.map(String::from).to_vec()))
}

/// The subfolders every course gets: cleaned, without empty names or case-only repeats.
pub fn set_subfolders(conn: &Connection, names: &[String]) -> Result<()> {
    let mut out: Vec<String> = Vec::new();
    for n in names.iter().filter(|n| !n.trim().is_empty()) {
        let n = folder_name(n);
        if !out.iter().any(|o| o.to_lowercase() == n.to_lowercase()) {
            out.push(n);
        }
    }
    let json = serde_json::to_string(&out).unwrap_or_default();
    settings::set(conn, settings::SUBFOLDERS, Some(&json))
}

/// Starts organising `folder` (it becomes the base folder links are stored against) and makes the
/// folders of every term and course there that has none yet: one the user has keeps the subfolders
/// it has.
pub fn turn_on(conn: &Connection, folder: &Path, subfolders: &[String]) -> Result<()> {
    reached(folder)?;
    use_folder(conn, folder)?;
    set_subfolders(conn, subfolders)?;
    ensure_all(conn).map(|_| ())
}

/// Refuses a folder that isn't there now.
pub fn reached(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        return Ok(());
    }
    Err(Error::Rule(format!(
        "The folder {} can't be reached. Connect its drive, or choose another folder.",
        folder.display()
    )))
}

/// `folder` is the University folder from now on, organised by Bagel.
fn use_folder(conn: &Connection, folder: &Path) -> Result<()> {
    // a University folder that is gone was moved here; one still in place keeps its links
    let old = settings::get(conn, settings::BASE_FOLDER)?;
    let moved = old.is_some_and(|b| !Path::new(&b).is_dir());
    links::set_base(conn, folder, moved)?;
    settings::set(conn, settings::ORGANISE, Some("1"))
}

pub fn turn_off(conn: &Connection) -> Result<()> {
    settings::set(conn, settings::ORGANISE, None)
}

/// `第二學期`, `大二`, `一年級` → the number.
fn chinese_number(name: &str) -> Option<u32> {
    let c: Vec<char> = name.chars().collect();
    let n = |c: char| "一二三四五六七八".chars().position(|x| x == c);
    (0..c.len()).find_map(|i| {
        let marked = i > 0 && "第大".contains(c[i - 1])
            || c.get(i + 1).is_some_and(|c| "學学年期".contains(*c));
        n(c[i])
            .filter(|_| marked)
            .and_then(|n| u32::try_from(n + 1).ok())
    })
}

/// Which year and which term of it, as in `Y2T1`: the number in the year's name, else its position;
/// the number in the term's name (`Semester 2`), else its place in the year by date.
pub(crate) fn term_place(conn: &Connection, term_id: i64) -> Result<(u32, u32)> {
    let (year, name): (String, String) = conn.query_row(
        "SELECT year, name FROM terms WHERE id = ?1",
        [term_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let numbers = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|d| !d.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let y = if let Some(d) = numbers(&year).first() {
        d.parse().unwrap_or(1)
    } else {
        let years = names(
            conn,
            "SELECT year FROM terms GROUP BY year ORDER BY min(starts IS NULL), min(starts), min(id)",
            [],
        )?;
        let at = years.iter().position(|x| *x == year).unwrap_or(0);
        chinese_number(&year).unwrap_or_else(|| u32::try_from(at + 1).unwrap_or(1))
    };
    let own = (numbers(&name).iter())
        .find_map(|d| d.parse().ok().filter(|n| (1..=9).contains(n)))
        .or_else(|| chinese_number(&name));
    if let Some(t) = own {
        return Ok((y, t));
    }
    let before: u32 = conn.query_row(
        "SELECT count(*) FROM terms WHERE year = ?1 AND (starts < (SELECT starts FROM terms WHERE id = ?2)
           OR (starts IS (SELECT starts FROM terms WHERE id = ?2) AND id < ?2))",
        params![year, term_id],
        |r| r.get(0),
    )?;
    Ok((y, before + 1))
}

/// The term's folder name, chosen and stored the first time: `Y<year>T<term>` by its `term_place`.
pub fn term_folder(conn: &Connection, term_id: i64) -> Result<String> {
    let stored: Option<String> =
        conn.query_row("SELECT folder FROM terms WHERE id = ?1", [term_id], |r| {
            r.get(0)
        })?;
    if let Some(f) = stored {
        return Ok(f);
    }
    let (y, t) = term_place(conn, term_id)?;
    let taken = names(
        conn,
        "SELECT folder FROM terms WHERE folder IS NOT NULL",
        [],
    )?;
    let name = unique(&folder_name(&format!("Y{y}T{t}")), &taken);
    conn.execute(
        "UPDATE terms SET folder = ?2 WHERE id = ?1",
        params![term_id, name],
    )?;
    Ok(name)
}

/// The course's folder name, chosen and stored the first time: its code.
pub fn course_folder(conn: &Connection, course_id: i64) -> Result<(i64, String)> {
    let (term, code, stored): (i64, String, Option<String>) = conn.query_row(
        "SELECT term_id, code, folder FROM courses WHERE id = ?1",
        [course_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    if let Some(f) = stored {
        return Ok((term, f));
    }
    // a name chosen while the folder is away could miss the one the user has for it
    relocate::reachable(conn)?;
    let taken = names(
        conn,
        "SELECT folder FROM courses WHERE term_id = ?1 AND folder IS NOT NULL",
        [term],
    )?;
    let name = existing_folder(conn, term, &code, &taken)?
        .unwrap_or_else(|| unique(&folder_name(&code), &taken));
    conn.execute(
        "UPDATE courses SET folder = ?2 WHERE id = ?1",
        params![course_id, name],
    )?;
    Ok((term, name))
}

/// A folder already in the term's folder whose name is `code` once spaces and case are ignored
/// (`ELEC 1010SEF` for ELEC1010SEF), so a course adopts the folder the user already has.
fn existing_folder(
    conn: &Connection,
    term: i64,
    code: &str,
    taken: &[String],
) -> Result<Option<String>> {
    let Some(root) = root(conn)? else {
        return Ok(None);
    };
    let Ok(entries) = std::fs::read_dir(root.join(term_folder(conn, term)?)) else {
        return Ok(None);
    };
    let want = crate::courses::normalise_code(code);
    Ok(entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_owned))
        .find(|n| {
            crate::courses::normalise_code(n) == want
                && !taken.iter().any(|t| t.to_lowercase() == n.to_lowercase())
        }))
}

fn names<P: rusqlite::Params>(conn: &Connection, sql: &str, p: P) -> Result<Vec<String>> {
    let mut st = conn.prepare(sql)?;
    Ok(st
        .query_map(p, |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// `name`, or `name (2)`... when another folder already has it (case ignored).
fn unique(name: &str, taken: &[String]) -> String {
    let free = |n: &str| !taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    (1..10_000)
        .map(|i| {
            if i == 1 {
                name.to_string()
            } else {
                format!("{name} ({i})")
            }
        })
        .find(|n| free(n))
        .unwrap_or_default()
}

/// Where a course's folder is (made or not), when Bagel organises.
pub fn course_dir(conn: &Connection, course_id: i64) -> Result<Option<PathBuf>> {
    let Some(root) = root(conn)? else {
        return Ok(None);
    };
    if crate::courses::course(conn, course_id)?.is_project() {
        return Ok(None); // projects keep their folders as links, wherever they are
    }
    let (term, course) = course_folder(conn, course_id)?;
    Ok(Some(root.join(term_folder(conn, term)?).join(course)))
}

/// Makes a course's folder, with its subfolders, when it isn't there yet. A folder that exists is
/// left as it is: the user may have chosen no subfolders in the import, or removed one.
pub fn ensure_course(conn: &Connection, course_id: i64) -> Result<Option<PathBuf>> {
    let Some(dir) = course_dir(conn, course_id)? else {
        return Ok(None);
    };
    relocate::reachable(conn)?;
    check_path(&dir)?;
    if !dir.is_dir() {
        make_subfolders(&dir, &subfolders(conn)?)?;
    }
    Ok(Some(dir))
}

fn make_subfolders(dir: &Path, names: &[String]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    for sub in names {
        std::fs::create_dir_all(dir.join(folder_name(sub)))?;
    }
    Ok(())
}

/// Makes every term's and course's folder that is missing; returns how many courses have one.
pub fn ensure_all(conn: &Connection) -> Result<usize> {
    let Some(root) = root(conn)? else {
        return Ok(0);
    };
    relocate::reachable(conn)?;
    for id in ids(conn, "SELECT id FROM terms")? {
        std::fs::create_dir_all(root.join(term_folder(conn, id)?))?;
    }
    let courses = ids(conn, "SELECT id FROM courses WHERE term_id IS NOT NULL")?;
    for &id in &courses {
        ensure_course(conn, id)?;
    }
    Ok(courses.len())
}

/// Makes the folder of one new term or course. Only that one: the folder of another that isn't
/// there may have been moved or renamed, and an empty one in its place would pass for it.
pub fn ensure(conn: &Connection, which: Folder) -> Result<()> {
    match (which, root(conn)?) {
        (Folder::Course(id), Some(_)) => ensure_course(conn, id).map(drop),
        (Folder::Term(id), Some(root)) => {
            relocate::reachable(conn)?;
            Ok(std::fs::create_dir_all(root.join(term_folder(conn, id)?))?)
        }
        _ => Ok(()),
    }
}

/// `ensure_all`, and the subfolders in every course folder: after the user chose them.
pub fn fill_all(conn: &Connection) -> Result<()> {
    ensure_all(conn)?;
    let subs = subfolders(conn)?;
    for id in ids(conn, "SELECT id FROM courses WHERE term_id IS NOT NULL")? {
        if let Some(dir) = course_dir(conn, id)? {
            make_subfolders(&dir, &subs)?;
        }
    }
    Ok(())
}

fn ids(conn: &Connection, sql: &str) -> Result<Vec<i64>> {
    let mut st = conn.prepare(sql)?;
    Ok(st
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// A term's or a course's folder, for "Rename the folder too".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Term(i64),
    Course(i64),
}

/// Renames the folder on disk (when it exists) and records the new name. Refused when another
/// folder already has the name, or while another term or course has this folder too: it would
/// lose its files.
pub fn rename_folder(conn: &Connection, which: Folder, new: &str) -> Result<String> {
    let new = folder_name(new);
    let (old, parent, taken) = match which {
        Folder::Term(id) => {
            let old = term_folder(conn, id)?;
            let taken = names(
                conn,
                "SELECT folder FROM terms WHERE folder IS NOT NULL AND id <> ?1",
                [id],
            )?;
            (old, root(conn)?, taken)
        }
        Folder::Course(id) => {
            let (term, old) = course_folder(conn, id)?;
            let taken = names(
                conn,
                "SELECT folder FROM courses WHERE term_id = ?1 AND folder IS NOT NULL AND id <> ?2",
                [term, id],
            )?;
            let parent = root(conn)?
                .map(|r| term_folder(conn, term).map(|t| r.join(t)))
                .transpose()?;
            (old, parent, taken)
        }
    };
    if new == old {
        return Ok(new);
    }
    if folder_shared(conn, which)? {
        let what = match which {
            Folder::Term(_) => "term",
            Folder::Course(_) => "course",
        };
        return Err(Error::Rule(format!(
            "Another {what} has the folder {old} too, so it keeps its name. Remove the {what} you don't need first."
        )));
    }
    if taken.iter().any(|t| t.to_lowercase() == new.to_lowercase()) {
        return Err(Error::Rule(format!(
            "There is already a folder called {new}. Choose another name."
        )));
    }
    let sql = match which {
        Folder::Term(_) => "UPDATE terms SET folder = ?2 WHERE id = ?1",
        Folder::Course(_) => "UPDATE courses SET folder = ?2 WHERE id = ?1",
    };
    let (Folder::Term(id) | Folder::Course(id)) = which;
    let Some(parent) = parent else {
        conn.execute(sql, params![id, new])?;
        return Ok(new);
    };
    let (from, to) = (parent.join(&old), parent.join(&new));
    relocate(conn, &from, &to, || {
        conn.execute(sql, params![id, new])?;
        Ok(())
    })?;
    Ok(new)
}

pub mod adopt;
mod bin;
mod clean;
mod home;
mod merge;
mod place;
mod relocate;
#[cfg(test)]
pub(crate) use bin::TEST_TRASH;
pub(crate) use bin::Trashed;
pub use clean::*;
pub(crate) use home::found_in;
pub use home::{away, choose_folder, gone, plain_name, stray_folders, unknown};
pub use merge::{merge_course, merge_term, twin};
pub use place::{Placing, course_subfolders, move_back, place, placing, undo_place};
pub use relocate::move_course;
use relocate::relocate;

#[cfg(test)]
mod tests;
