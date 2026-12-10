//! "Import this folder" (owner request, 10 December 2026): read a University folder the user
//! already keeps (`Y1T1/ELEC 1010SEF/…`, plus folders for societies and projects), and after
//! the user has answered the questions, add its terms, courses and projects with their folders.
//! Nothing on disk is moved, renamed or deleted.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};

use crate::courses::{self, CourseInput};
use crate::links::{self, Owner};
use crate::{Result, settings};

/// What Bagel found in one folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub folder: String,
    /// The course code, when the name looks like one (`ELEC 1010SEF` → `ELEC1010SEF`).
    pub code: Option<String>,
}

/// A `Y<year>T<term>` folder and what is inside it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundTerm {
    pub folder: String,
    pub year: u32,
    pub term: u32,
    pub inside: Vec<Found>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub terms: Vec<FoundTerm>,
    /// Top-level folders that are not terms: societies, projects, or nothing to Bagel.
    pub others: Vec<String>,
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

/// `ELEC 1010SEF`, `LC E007F`, `GEN1025`: 2–6 letters, 3–4 digits, then up to 4 letters or
/// digits. `ENGL`, `Kickstart` and `CTF` are not codes.
pub fn course_code(name: &str) -> Option<String> {
    let code = courses::normalise_code(name);
    let letters = code.chars().take_while(char::is_ascii_alphabetic).count();
    let digits = code[letters..]
        .chars()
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
    let mut out: Vec<String> = std::fs::read_dir(path)
        .map(|e| {
            e.flatten()
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().to_str().map(str::to_owned))
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Reads the folder's first two levels. Files are ignored.
pub fn scan(root: &Path) -> Scan {
    let mut scan = Scan::default();
    for name in dirs(root) {
        match term_name(&name) {
            Some((year, term)) => {
                let inside = dirs(&root.join(&name))
                    .into_iter()
                    .map(|folder| Found {
                        code: course_code(&folder),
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
    /// The subfolders each course gets when organising; empty adds none.
    pub subfolders: Vec<String>,
    pub terms: Vec<PlanTerm>,
    pub projects: Vec<PlanProject>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanTerm {
    pub folder: String,
    pub year: String,
    pub name: String,
    pub courses: Vec<PlanCourse>,
}

#[derive(Clone, Debug, Default)]
pub struct PlanCourse {
    /// The folder inside the term's folder.
    pub folder: String,
    pub code: String,
    pub name: String,
    pub credits: u32,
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

/// Adds what the plan says, in one transaction. Terms and projects already in Bagel (same year
/// and name, same project name) are used, not repeated.
pub fn import(conn: &Connection, plan: &Plan) -> Result<Added> {
    let tx = conn.unchecked_transaction()?;
    let mut added = Added::default();
    let existing = courses::terms(&tx)?;
    let mut course_dirs = Vec::new();
    for t in &plan.terms {
        let by_folder: Option<i64> = tx
            .query_row("SELECT id FROM terms WHERE folder = ?1", [&t.folder], |r| {
                r.get(0)
            })
            .optional()?;
        let term = if let Some(id) = by_folder {
            id
        } else if let Some(e) = existing
            .iter()
            .find(|e| e.year.trim() == t.year.trim() && e.name.trim() == t.name.trim())
        {
            e.id
        } else {
            added.terms += 1;
            courses::add_term(&tx, &t.year, &t.name, None, None)?
        };
        tx.execute(
            "UPDATE terms SET folder = ?2 WHERE id = ?1 AND folder IS NULL",
            rusqlite::params![term, t.folder],
        )?;
        let have = courses::courses(&tx, term)?;
        for c in &t.courses {
            let code = courses::normalise_code(&c.code);
            let id = if let Some(h) = have.iter().find(|h| h.code == code) {
                added.matched += 1;
                h.id
            } else {
                added.courses += 1;
                let input = CourseInput {
                    code: c.code.clone(),
                    name: c.name.clone(),
                    credits: c.credits,
                    ..CourseInput::default()
                };
                courses::add_course(&tx, term, &input)?
            };
            tx.execute(
                "UPDATE courses SET folder = ?2 WHERE id = ?1 AND folder IS NULL",
                rusqlite::params![id, c.folder],
            )?;
            course_dirs.push((id, plan.root.join(&t.folder).join(&c.folder)));
        }
    }
    if plan.organise {
        super::turn_on(&tx, &plan.root, &plan.subfolders)?;
    } else if settings::get(&tx, settings::BASE_FOLDER)?.is_none() {
        // links inside the folder are stored relative to it, so they survive a move or sync
        settings::set(&tx, settings::BASE_FOLDER, plan.root.to_str())?;
    }
    for (id, dir) in &course_dirs {
        if !plan.organise {
            link_folder(&tx, Owner::Course(*id), dir, None)?;
        }
        // lecture and tutorial folders the organised subfolders don't already cover
        let organised = if plan.organise {
            plan.subfolders.clone()
        } else {
            Vec::new()
        };
        for sub in dirs(dir) {
            if let Some(tag) = tag_for(&sub)
                && !organised
                    .iter()
                    .any(|o| o.to_lowercase() == sub.to_lowercase())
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
