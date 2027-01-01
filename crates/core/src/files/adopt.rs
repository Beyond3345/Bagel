//! "Import this folder" (owner request, 10 December 2026): read a University folder the user
//! already keeps (`Y1T1/ELEC 1010SEF/…`, plus folders for societies and projects), and after
//! the user has answered the questions, add its terms, courses and projects with their folders.
//! Nothing on disk is moved, renamed or deleted.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::courses::{self, CourseInput};
use crate::links::{self, Owner, nfc};
use crate::{Result, settings};

mod course_file;
pub use course_file::*;
mod names;
mod row;
pub use row::FileRow;
mod setup_file;
pub use setup_file::*;
mod terms;
pub use terms::*;

/// What Bagel found in one folder.
#[derive(Clone, Debug)]
pub struct Found {
    pub folder: String,
    /// The course code, when the name looks like one (`ELEC 1010SEF` → `ELEC1010SEF`).
    pub code: Option<String>,
    /// The text of the folder's `bagel-course.txt`, when it has one.
    pub file: Option<FileText>,
}

/// A term's folder and what is inside it.
#[derive(Clone, Debug)]
pub struct FoundTerm {
    /// Relative to the root: `Y1T1`, or in a year's folder `Year 1/Semester 1`. Empty for course
    /// folders that stand at the top.
    pub folder: String,
    pub year: u32,
    pub term: u32,
    pub inside: Vec<Found>,
    /// What the year's and the term's own folders are called.
    pub names: Option<(String, String)>,
}

impl FoundTerm {
    /// `Y1T1` and `Y1-T1`: one term, written twice. `Y1T1 (2)` is another.
    pub fn same_term(&self, o: &Self) -> bool {
        (self.year, self.term) == (o.year, o.term)
            && !is_second(&self.folder)
            && !is_second(&o.folder)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub terms: Vec<FoundTerm>,
    /// Top-level folders that are not terms: societies, projects, or nothing to Bagel.
    pub others: Vec<String>,
    /// The folder's `bagel-setup.txt`, when it has one.
    pub setup: Option<SetupFile>,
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

/// `CIVL3110 Steel Structures` as its code and name, for a folder the user says is a course.
pub fn code_and_name(folder: &str) -> Option<(String, String)> {
    let breaks = folder.match_indices([' ', '_', '-']).map(|(i, _)| i);
    breaks.take(2).find_map(|i| {
        let name = folder[i..].trim_start_matches([' ', '_', '-']);
        let code = course_code(&folder[..i])?;
        // a number may still belong to the code
        let named = name.starts_with(char::is_alphabetic);
        named.then(|| (code, name.to_owned()))
    })
}

pub(super) fn dirs(path: &Path) -> Vec<String> {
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

/// Whether there is something to import: a term folder with a folder in it, or `bagel-setup.txt`.
/// Asked before `turn_on`, which makes term and course folders of its own.
pub fn worth_reading(root: &Path) -> bool {
    root.join(SETUP_FILE).is_file() || (names::terms(root).0.iter()).any(|t| !t.inside.is_empty())
}

/// The folders in a term's folder.
fn inside(root: &Path, term: &str) -> Vec<Found> {
    let dir = root.join(term);
    dirs(&dir)
        .into_iter()
        .map(|folder| Found {
            code: course_code(&folder),
            file: read_text(&dir.join(&folder).join(COURSE_FILE)),
            folder,
        })
        .collect()
}

/// Reads the folder's first levels, which can take a while on a cloud drive. Files are ignored, except Bagel's own two.
pub fn scan(root: &Path) -> Scan {
    let (terms, others) = names::terms(root);
    Scan {
        terms,
        others,
        setup: read_setup_file(root),
    }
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
    pub term: Which,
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
    /// The text of its `bagel-course.txt` as it was shown; read from the disk without one.
    pub file: Option<FileText>,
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
pub(super) fn tag_for(name: &str) -> Option<&'static str> {
    [links::LECTURES, links::TUTORIALS]
        .into_iter()
        .find(|tag| links::means(tag, name))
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
pub(super) fn same_name(a: &str, b: &str) -> bool {
    nfc(a).to_lowercase() == nfc(b).to_lowercase()
}

/// What the import does with one planned course.
#[derive(Clone, Debug)]
pub struct CourseSeen {
    id: i64,
    dir: PathBuf,
    pub folder: String,
    /// The course Bagel has for it.
    pub known: Option<Known>,
    /// What its `bagel-course.txt` adds, and what of it can't be used.
    pub news: Vec<String>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    pub code: String,
    pub name: String,
    pub credits: f64,
    /// Known by its folder, so the code in the plan says nothing.
    pub by_folder: bool,
}

/// What the import does with one planned term.
#[derive(Clone, Debug)]
pub struct TermSeen {
    pub folder: String,
    pub known: bool,
    /// The dates it will have, and which of `bagel-setup.txt` are kept out.
    pub dates: TermDates,
    pub problems: Vec<String>,
    pub courses: Vec<CourseSeen>,
}

/// Adds one planned term with its courses.
fn add_term(
    conn: &Connection,
    plan: &Plan,
    t: &PlanTerm,
    root: Root,
    added: &mut Added,
) -> Result<TermSeen> {
    let ours = plan.organise || root == Root::Same;
    // perhaps in another place, so links go along when a folder in it has another name
    let follow = root != Root::Other;
    let (term, had) = term_for(conn, t, root)?;
    added.terms += usize::from(!had);
    if plan.organise && !follow {
        // that name was for a folder in the University folder left behind
        clear_folder(conn, &t.folder, term)?;
    }
    let before = added.problems.len();
    // before its courses: their dates without a year follow it
    add_dates(conn, term, &t.folder, t.dates, added)?;
    let mut seen = TermSeen {
        folder: t.folder.clone(),
        known: had,
        dates: dates_of(conn, term)?,
        problems: added.problems[before..].to_vec(),
        courses: Vec::new(),
    };
    // a term's folder in the University folder has one name, so one in a year's folder is linked
    let ours = ours && !t.folder.is_empty() && !t.folder.contains('/');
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
    let homes = homes(conn, &plan.root)?;
    for c in &t.courses {
        let code = courses::normalise_code(&c.code);
        let dir = parent.join(&c.folder);
        let by_folder = if ours {
            course_with(conn, term, &c.folder)?
        } else {
            None
        };
        let by_code = || -> Result<Option<i64>> {
            let have = courses::courses(conn, term)?;
            Ok(have.into_iter().find(|h| h.code == code).map(|h| h.id))
        };
        let by_link = || {
            let at = homes.iter().find(|(_, home)| {
                links::strip_base(home, &dir).is_some_and(|rest| rest.is_empty())
            });
            at.map(|(id, _)| *id)
        };
        let (known, by_folder) = match (by_folder, by_code()?) {
            (Some(id), _) => (Some(id), true),
            (None, Some(id)) => (Some(id), false),
            (None, None) => (by_link(), true),
        };
        let was = known.map(|id| courses::course(conn, id)).transpose()?;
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
            courses::add_course(conn, term, &input).map_err(|e| in_folder(&c.folder, e))?
        };
        let code = was.as_ref().map_or(&code, |w| &w.code).clone();
        let (news, problems) = (added.news.len(), added.problems.len());
        if let Some(first) = seen.courses.iter().find(|o| o.id == id) {
            added.problems.push(format!(
                "{code}: {} and {} are the same course, so the second folder is linked to it",
                first.folder, c.folder
            ));
        } else {
            added.matched += usize::from(known.is_some());
            let here = was.as_ref().is_none_or(|w| w.term_id == Some(term));
            if here && let Some(m) = adopt_folder(conn, "courses", id, &parent, &c.folder, ours)? {
                moves.push(m);
                if follow {
                    links::repoint(conn, &moves)?;
                }
            }
        }
        if let Some(text) = c.file.clone().or_else(|| read_text(&dir.join(COURSE_FILE))) {
            let file = course_file(&text, course_file::years(conn, id)?);
            add_from_file(conn, id, &dir, &file, added)?;
        }
        // after its file, which may name a colour
        if was.is_none() {
            courses::colour_new(conn, id)?;
        }
        let named = format!("{code}: ");
        seen.courses.push(CourseSeen {
            id,
            dir,
            folder: c.folder.clone(),
            known: was.map(|w| Known {
                code: w.code,
                name: w.name,
                credits: w.credits,
                by_folder,
            }),
            news: added.news[news..].to_vec(),
            problems: added.problems[problems..]
                .iter()
                .map(|p| p.strip_prefix(&named).unwrap_or(p).to_owned())
                .collect(),
        });
    }
    Ok(seen)
}

/// Adds what the plan says, in one transaction. Terms, courses and projects already in Bagel
/// (same folder, same year and name, same code, same project name) are used, not repeated; a course
/// already there gets what is new in its `bagel-course.txt`.
pub fn import(conn: &Connection, plan: &Plan) -> Result<Added> {
    let tx = conn.unchecked_transaction()?;
    let (added, _) = add_all(&tx, plan, true)?;
    tx.commit()?;
    Ok(added)
}

/// What `import` would do with this plan: done for real, except on the disk, then taken back, so
/// the two can't differ.
pub fn preview(conn: &Connection, plan: &Plan) -> Result<(Added, Vec<TermSeen>)> {
    undone(conn, || add_all(conn, plan, false))
}

/// `disk`: make the folders and subfolders of an organised folder too.
fn add_all(conn: &Connection, plan: &Plan, disk: bool) -> Result<(Added, Vec<TermSeen>)> {
    let mut added = Added::default();
    // first, so links inside the folder are stored relative to it and survive a move or sync
    let root = root_is(conn, &plan.root)?;
    let no_base = settings::get(conn, settings::BASE_FOLDER)?.is_none();
    if plan.organise {
        super::use_folder(conn, &plan.root)?;
    } else if no_base {
        links::set_base(conn, &plan.root, true)?;
    }
    if let Some(g) = &plan.grading
        && grading_differs(conn, g)?
    {
        crate::study::use_grading(conn, g.scale, &g.bands)?;
        added.grading = true;
    }
    let mut seen = Vec::new();
    for t in &plan.terms {
        seen.push(add_term(conn, plan, t, root, &mut added)?);
    }
    let found = || seen.iter().flat_map(|t| &t.courses);
    if plan.organise && disk {
        for c in found() {
            if let Some(dir) = super::course_dir(conn, c.id)? {
                super::make_subfolders(&dir, &plan.subfolders)?;
            }
        }
        super::ensure_all(conn)?;
    }
    let subfolders = super::subfolders(conn)?;
    for CourseSeen { id, dir, .. } in found() {
        let home = super::course_dir(conn, *id)?;
        let organised =
            home.is_some_and(|h| links::strip_base(&h, dir).is_some_and(|rest| rest.is_empty()));
        if !organised {
            link_folder(conn, Owner::Course(*id), dir, None)?;
        }
        // lecture and tutorial folders the organised subfolders don't already cover
        for sub in dirs(dir) {
            if let Some(tag) = tag_for(&sub)
                && !(organised && subfolders.iter().any(|o| same_name(o, &sub)))
            {
                link_folder(conn, Owner::Course(*id), &dir.join(&sub), Some(tag))?;
            }
        }
    }
    let have = courses::projects(conn)?;
    for p in &plan.projects {
        let id = if let Some(h) = have
            .iter()
            .find(|h| h.name.to_lowercase() == p.name.trim().to_lowercase())
        {
            added.matched += 1;
            h.id
        } else {
            added.projects += 1;
            courses::add_project(conn, &p.kind, &p.name, None, None)?
        };
        for f in &p.folders {
            link_folder(conn, Owner::Course(id), &plan.root.join(f), None)?;
        }
    }
    Ok((added, seen))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_look;
