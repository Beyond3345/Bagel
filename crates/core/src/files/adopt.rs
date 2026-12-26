//! "Import this folder" (owner request, 10 December 2026): read a University folder the user
//! already keeps (`Y1T1/ELEC 1010SEF/…`, plus folders for societies and projects), and after
//! the user has answered the questions, add its terms, courses and projects with their folders.
//! Nothing on disk is moved, renamed or deleted.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::courses::{self, CourseInput};
use crate::dates::Year;
use crate::links::{self, Owner, nfc};
use crate::{Result, settings};

mod course_file;
pub use course_file::*;
mod setup_file;
pub use setup_file::*;

/// What Bagel found in one folder.
#[derive(Clone, Debug)]
pub struct Found {
    pub folder: String,
    /// The course code, when the name looks like one (`ELEC 1010SEF` → `ELEC1010SEF`).
    pub code: Option<String>,
    /// The folder's `bagel-course.txt`, when it has one.
    pub file: Option<CourseFile>,
}

/// A `Y<year>T<term>` folder and what is inside it.
#[derive(Clone, Debug)]
pub struct FoundTerm {
    pub folder: String,
    pub year: u32,
    pub term: u32,
    pub inside: Vec<Found>,
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub terms: Vec<FoundTerm>,
    /// Top-level folders that are not terms: societies, projects, or nothing to Bagel.
    pub others: Vec<String>,
    /// The folder's `bagel-setup.txt`, when it has one.
    pub setup: Option<SetupFile>,
}

/// `Y2T1` → (2, 1); case and a space or dash between the parts are allowed.
pub fn term_name(name: &str) -> Option<(u32, u32)> {
    let s: String = name
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '_'))
        .collect::<String>()
        .to_uppercase();
    let rest = s.strip_prefix('Y')?;
    let (y, t) = rest.split_once('T')?;
    Some((y.parse().ok()?, t.parse().ok()?))
}

/// `ELEC 1010SEF`, `LC E007F`, `GEN1025`, `MATH10560`: 2–6 letters, 3–4 digits, then up to 4
/// letters or digits. `ENGL`, `Kickstart` and `CTF` are not codes.
pub fn course_code(name: &str) -> Option<String> {
    let code = courses::normalise_code(name);
    let letters = code.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = code[letters..]
        .chars()
        .take(4)
        .take_while(char::is_ascii_digit)
        .count();
    let tail = &code[letters + digits..];
    let ok = (2..=6).contains(&letters)
        && (3..=4).contains(&digits)
        && tail.len() <= 4
        && tail.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then_some(code)
}

fn dirs(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(path).map_or_default(|e| {
        e.flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(str::to_owned))
            .filter(|n| !n.starts_with('.'))
            .collect()
    });
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Reads the folder's first two levels. Files are ignored, except Bagel's own two.
pub fn scan(root: &Path) -> Scan {
    let mut scan = Scan {
        setup: read_setup_file(root),
        ..Scan::default()
    };
    for name in dirs(root) {
        match term_name(&name) {
            Some((year, term)) => {
                let inside = dirs(&root.join(&name))
                    .into_iter()
                    .map(|folder| Found {
                        code: course_code(&folder),
                        file: read_course_file(&root.join(&name).join(&folder), Year::nearest()),
                        folder,
                    })
                    .collect();
                scan.terms.push(FoundTerm {
                    folder: name,
                    year,
                    term,
                    inside,
                });
            }
            None => scan.others.push(name),
        }
    }
    scan.terms.sort_by_key(|t| (t.year, t.term));
    scan
}

/// The answers to the import's questions.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub root: PathBuf,
    /// Organise this folder from now on (it becomes Bagel's University folder).
    pub organise: bool,
    /// The subfolders the planned courses get when organising; empty adds none. The list in
    /// Settings, for courses added later, stays as it is.
    pub subfolders: Vec<String>,
    /// Use this grading system and its bands, before any grade or target is read.
    pub grading: Option<Grading>,
    pub terms: Vec<PlanTerm>,
    pub projects: Vec<PlanProject>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanTerm {
    pub folder: String,
    pub year: String,
    pub name: String,
    /// Its dates from `bagel-setup.txt`; ones Bagel has already stay.
    pub dates: TermDates,
    pub courses: Vec<PlanCourse>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanCourse {
    /// The folder inside the term's folder.
    pub folder: String,
    pub code: String,
    pub name: String,
    pub credits: f64,
}

#[derive(Clone, Debug, Default)]
pub struct PlanProject {
    pub kind: String,
    pub name: String,
    /// Folders to link, relative to the root (`Robocon`, `Y1T1/Kickstart`).
    pub folders: Vec<String>,
}

/// What `import` added, for the closing summary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub terms: usize,
    pub courses: usize,
    pub projects: usize,
    /// Courses and projects that already existed and only got their folder.
    pub matched: usize,
    /// Assessments added from `bagel-course.txt` files.
    pub assessments: usize,
    /// Marks filled in from those files for assessments that had none.
    pub marks: usize,
    /// Working files linked, targets and final grades set from those files.
    pub files: usize,
    pub targets: usize,
    pub grades: usize,
    /// Courses that got their icon or colour.
    pub looks: usize,
    /// Terms that got dates, and whether the grading system was changed, from `bagel-setup.txt`.
    pub dated: usize,
    pub grading: bool,
    /// All of these in words, one by one, for asking first (`look`).
    pub news: Vec<String>,
    /// Rows or lines that were skipped, with the course they belong to, and files left behind.
    pub problems: Vec<String>,
}

impl Added {
    /// "2 assessments, 1 mark and 1 target": what came from `bagel-course.txt` files; empty for
    /// nothing.
    pub fn from_files(&self) -> String {
        let count = |n: usize, what: &str| match n {
            0 => None,
            1 => Some(format!("1 {what}")),
            n => Some(format!(
                "{n} {}",
                what.replace("icon or colour", "icons or colour") + "s"
            )),
        };
        let mut parts: Vec<String> = [
            count(self.assessments, "assessment"),
            count(self.marks, "mark"),
            count(self.files, "linked file"),
            count(self.targets, "target"),
            count(self.grades, "final grade"),
            count(self.looks, "icon or colour"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let last = parts.pop().unwrap_or_default();
        if parts.is_empty() {
            last
        } else {
            format!("{} and {last}", parts.join(", "))
        }
    }
}

/// Subfolders whose name means lectures or tutorials, linked with that tag so the course page's
/// Lectures and Tutorials tabs find them.
fn tag_for(name: &str) -> Option<&'static str> {
    let n = name.to_lowercase();
    if n.contains("lect") || n.contains("講義") || n.contains("讲义") {
        Some(links::LECTURES)
    } else if n.contains("tut") || n.contains("習題") || n.contains("习题") {
        Some(links::TUTORIALS)
    } else {
        None
    }
}

fn link_folder(conn: &Connection, owner: Owner, path: &Path, tag: Option<&str>) -> Result<()> {
    match links::add_link(conn, owner, "folder", path, None) {
        Ok(id) => {
            if let Some(tag) = tag {
                links::set_label(conn, id, None, &[tag.to_owned()])?;
            }
            Ok(())
        }
        // already linked: the import was run before
        Err(crate::Error::Rule(_)) => Ok(()),
        Err(e) => Err(e),
    }
}

/// One name for a folder, whatever the case and the Unicode form the disk hands back.
fn same_name(a: &str, b: &str) -> bool {
    nfc(a).to_lowercase() == nfc(b).to_lowercase()
}

/// Records `found` as the folder of a term or course. A name Bagel had already chosen gives way
/// when nothing is in that folder, or it isn't there: the user's own folder is the real one.
/// Returns the replaced folder and the real one, for what was linked inside.
fn adopt_folder(
    conn: &Connection,
    table: &str,
    id: i64,
    parent: &Path,
    found: &str,
    ours: bool,
) -> Result<Option<(PathBuf, PathBuf)>> {
    let stored: Option<String> = conn.query_row(
        &format!("SELECT folder FROM {table} WHERE id = ?1"),
        [id],
        |r| r.get(0),
    )?;
    let old = stored.as_ref().map(|s| parent.join(s));
    if let (Some(s), Some(old)) = (&stored, &old)
        && (same_name(s, found) || !ours || super::has_files(old))
    {
        return Ok(None);
    }
    conn.execute(
        &format!("UPDATE {table} SET folder = ?2 WHERE id = ?1"),
        rusqlite::params![id, found],
    )?;
    Ok(old.map(|old| (old, parent.join(found))))
}

/// The term a planned one means: the one with its folder, else the same year and name, else new.
fn term_for(conn: &Connection, t: &PlanTerm, added: &mut Added) -> Result<i64> {
    let mut st = conn.prepare("SELECT id, folder FROM terms WHERE folder IS NOT NULL")?;
    let folders: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some((id, _)) = folders.iter().find(|(_, f)| same_name(f, &t.folder)) {
        return Ok(*id);
    }
    if let Some(e) = courses::terms(conn)?
        .iter()
        .find(|e| e.year.trim() == t.year.trim() && e.name.trim() == t.name.trim())
    {
        return Ok(e.id);
    }
    added.terms += 1;
    courses::add_term(conn, &t.year, &t.name, None, None).map_err(|e| match e {
        crate::Error::Rule(why) => crate::Error::Rule(format!("{}: {why}", t.folder)),
        e => e,
    })
}

/// Adds one planned term with its courses; returns each course with the folder it was found in.
/// `ours`: the plan's root is the University folder now. `follow`: it was before too, perhaps in
/// another place, so links go along when a folder in it turns out to have another name.
fn add_term(
    conn: &Connection,
    plan: &Plan,
    t: &PlanTerm,
    (ours, follow): (bool, bool),
    added: &mut Added,
) -> Result<Vec<(i64, PathBuf)>> {
    let term = term_for(conn, t, added)?;
    // before its courses: their dates without a year follow it
    add_dates(conn, term, &t.folder, t.dates, added)?;
    let mut moves = Vec::new();
    moves.extend(adopt_folder(
        conn, "terms", term, &plan.root, &t.folder, ours,
    )?);
    if follow {
        links::repoint(conn, &moves)?;
    }
    // a term that keeps another folder keeps its courses' folders in there too
    let ours = ours && same_name(&super::term_folder(conn, term)?, &t.folder);
    let parent = plan.root.join(&t.folder);
    let mut have: Vec<(String, i64)> = courses::courses(conn, term)?
        .into_iter()
        .map(|c| (c.code, c.id))
        .collect();
    let mut out: Vec<(i64, PathBuf)> = Vec::new();
    for c in &t.courses {
        let code = courses::normalise_code(&c.code);
        let dir = parent.join(&c.folder);
        let known = have.iter().find(|(h, _)| *h == code).map(|(_, id)| *id);
        let id = if let Some(id) = known {
            id
        } else {
            added.courses += 1;
            let input = CourseInput {
                code: c.code.clone(),
                name: c.name.clone(),
                credits: c.credits,
                ..CourseInput::default()
            };
            let id = courses::add_course(conn, term, &input)?;
            have.push((code.clone(), id));
            id
        };
        if let Some((_, first)) = out.iter().find(|(o, _)| *o == id) {
            added.problems.push(format!(
                "{code}: {} and {} are the same course, so the second folder is linked to it",
                first.file_name().unwrap_or_default().to_string_lossy(),
                c.folder
            ));
        } else {
            added.matched += usize::from(known.is_some());
            if let Some(m) = adopt_folder(conn, "courses", id, &parent, &c.folder, ours)? {
                moves.push(m);
                if follow {
                    links::repoint(conn, &moves)?;
                }
            }
        }
        if let Some(file) = read_course_file(&dir, course_file::years(conn, id)?) {
            add_from_file(conn, id, &dir, &file, added)?;
        }
        out.push((id, dir));
    }
    Ok(out)
}

/// Adds what the plan says, in one transaction. Terms, courses and projects already in Bagel
/// (same year and name, same code, same project name) are used, not repeated; a course already
/// there gets what is new in its `bagel-course.txt`.
pub fn import(conn: &Connection, plan: &Plan) -> Result<Added> {
    let tx = conn.unchecked_transaction()?;
    let mut added = Added::default();
    // first, so links inside the folder are stored relative to it and survive a move or sync
    let base = settings::get(&tx, settings::BASE_FOLDER)?.map(PathBuf::from);
    let same = base
        .as_ref()
        .is_none_or(|b| links::strip_base(b, &plan.root).is_some_and(|rest| rest.is_empty()));
    // gone counts as moved here, as in `use_folder`; a different folder leaves the links to the
    // old one alone: other computers may still use it
    let follow = same || base.as_ref().is_some_and(|b| !b.is_dir());
    if plan.organise {
        let left = super::use_folder(&tx, &plan.root)?;
        added.problems.extend(links::left_behind(left));
    } else if base.is_none() {
        links::set_base(&tx, &plan.root, true)?;
    }
    let ours = plan.organise || same;
    if let Some(g) = &plan.grading
        && grading_differs(&tx, g)?
    {
        crate::study::use_grading(&tx, g.scale, &g.bands)?;
        added.grading = true;
    }
    let mut found = Vec::new();
    for t in &plan.terms {
        found.extend(add_term(&tx, plan, t, (ours, follow), &mut added)?);
    }
    if plan.organise {
        for (id, _) in &found {
            if let Some(dir) = super::course_dir(&tx, *id)? {
                super::make_subfolders(&dir, &plan.subfolders)?;
            }
        }
        super::ensure_all(&tx)?;
    }
    let subfolders = super::subfolders(&tx)?;
    for (id, dir) in &found {
        let home = super::course_dir(&tx, *id)?;
        let organised =
            home.is_some_and(|h| links::strip_base(&h, dir).is_some_and(|rest| rest.is_empty()));
        if !organised {
            link_folder(&tx, Owner::Course(*id), dir, None)?;
        }
        // lecture and tutorial folders the organised subfolders don't already cover
        for sub in dirs(dir) {
            if let Some(tag) = tag_for(&sub)
                && !(organised && subfolders.iter().any(|o| same_name(o, &sub)))
            {
                link_folder(&tx, Owner::Course(*id), &dir.join(&sub), Some(tag))?;
            }
        }
    }
    let have = courses::projects(&tx)?;
    for p in &plan.projects {
        let id = if let Some(h) = have
            .iter()
            .find(|h| h.name.to_lowercase() == p.name.trim().to_lowercase())
        {
            added.matched += 1;
            h.id
        } else {
            added.projects += 1;
            courses::add_project(&tx, &p.kind, &p.name, None, None)?
        };
        for f in &p.folders {
            link_folder(&tx, Owner::Course(id), &plan.root.join(f), None)?;
        }
    }
    tx.commit()?;
    Ok(added)
}

#[cfg(test)]
mod tests;
