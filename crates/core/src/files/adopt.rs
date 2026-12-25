//! "Import this folder" (owner request, 10 December 2026): read a University folder the user
//! already keeps (`Y1T1/ELEC 1010SEF/…`, plus folders for societies and projects), and after
//! the user has answered the questions, add its terms, courses and projects with their folders.
//! Nothing on disk is moved, renamed or deleted.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};

use crate::courses::{self, AssessmentInput, CourseInput};
use crate::links::{self, Owner};
use crate::{Result, settings};

/// What Bagel found in one folder.
#[derive(Clone, Debug)]
pub struct Found {
    pub folder: String,
    /// The course code, when the name looks like one (`ELEC 1010SEF` → `ELEC1010SEF`).
    pub code: Option<String>,
    /// The folder's `bagel-course.txt`, when it has one.
    pub file: Option<CourseFile>,
}

/// The file an agent or the user writes in a course folder before the import
/// (docs/agent-folder-guide.md): `key: value` lines, then the assessment table.
pub const COURSE_FILE: &str = "bagel-course.txt";

/// What `bagel-course.txt` says.
#[derive(Clone, Debug, Default)]
pub struct CourseFile {
    pub name: Option<String>,
    pub credits: Option<u32>,
    /// As written: `85`, `85%`, `3.7` or `A-`, read with the grading system at import.
    pub target: Option<String>,
    /// The final grade, when the course is over.
    pub grade: Option<String>,
    pub rows: Vec<FileRow>,
    /// Lines that couldn't be read, shown before importing.
    pub problems: Vec<String>,
}

/// One assessment line of a course file.
#[derive(Clone, Debug)]
pub struct FileRow {
    pub assessment: AssessmentInput,
    /// Score and maximum (`8/10`), when marked.
    pub score: Option<(f64, f64)>,
    /// Its working files, relative to the course folder (`Assignments/A1; report.tex`).
    pub files: Vec<String>,
}

/// `8/10` → (8, 10).
fn score_cell(cell: &str) -> Option<(f64, f64)> {
    let (s, m) = cell.split_once('/')?;
    let (s, m) = (s.trim().parse::<f64>().ok()?, m.trim().parse::<f64>().ok()?);
    (m > 0.0 && (0.0..=m).contains(&s)).then_some((s, m))
}

/// Reads a course file's text. Lines starting with `#` are comments.
pub fn parse_course_file(text: &str) -> CourseFile {
    let mut f = CourseFile::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.contains('|')
            && !line.contains('\t')
            && let Some((key, value)) = line.split_once(':')
        {
            let value = value.trim().to_owned();
            match key.trim().to_lowercase().as_str() {
                "name" => f.name = Some(value).filter(|v| !v.is_empty()),
                "credits" => match value.parse::<u32>() {
                    Ok(n) if n > 0 => f.credits = Some(n),
                    _ => f
                        .problems
                        .push(format!("credits: {value} is not a whole number above 0")),
                },
                "target" => f.target = Some(value).filter(|v| !v.is_empty()),
                "grade" => f.grade = Some(value).filter(|v| !v.is_empty()),
                _ => f.problems.push(format!("unknown line: {line}")),
            }
            continue;
        }
        match crate::import::parse_row(line) {
            Some(Ok(mut a)) => {
                if a.due.is_empty() {
                    f.problems
                        .push(format!("{}: no due date (YYYY-MM-DD)", a.title));
                    continue;
                }
                let cells = crate::import::split_cells(line);
                let score = cells.iter().copied().find_map(score_cell);
                a.max_score = score.map(|(_, m)| m);
                // after the title, a cell that isn't a weight, date, time or score lists files
                let files = cells
                    .into_iter()
                    .filter(|c| {
                        *c != a.title
                            && !c.ends_with('%')
                            && crate::import::parse_date(c).is_none()
                            && crate::import::time_cell(c).is_none()
                            && score_cell(c).is_none()
                    })
                    .flat_map(|c| c.split(';'))
                    .map(|p| p.trim().to_owned())
                    .filter(|p| !p.is_empty())
                    .collect();
                f.rows.push(FileRow {
                    assessment: a,
                    score,
                    files,
                });
            }
            Some(Err(e)) => f.problems.push(e),
            None => {}
        }
    }
    f
}

fn read_course_file(dir: &Path) -> Option<CourseFile> {
    std::fs::read_to_string(dir.join(COURSE_FILE))
        .ok()
        .map(|t| parse_course_file(&t))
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
                        file: read_course_file(&root.join(&name).join(&folder)),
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
    /// Assessments added from `bagel-course.txt` files.
    pub assessments: usize,
    /// Rows or lines that were skipped, with the course they belong to.
    pub problems: Vec<String>,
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

/// A new course's target, final grade and assessments (with marks) from its file. A row Bagel
/// refuses (weights over 100%, a bad date) is skipped and listed, not fatal.
fn add_from_file(
    conn: &Connection,
    id: i64,
    code: &str,
    dir: &Path,
    file: &CourseFile,
    added: &mut Added,
) -> Result<()> {
    let bands = crate::study::bands(conn)?;
    let mut problem = |what: String| added.problems.push(format!("{code}: {what}"));
    for p in &file.problems {
        problem(p.clone());
    }
    if let Some(t) = &file.target {
        match crate::grades::parse_target(t, &bands) {
            Ok(target) => {
                conn.execute(
                    "UPDATE courses SET target = ?2 WHERE id = ?1",
                    rusqlite::params![id, target],
                )?;
            }
            Err(e) => problem(format!("target {t}: {e}")),
        }
    }
    let mut n = 0;
    for row in &file.rows {
        let a = &row.assessment;
        match courses::add_assessment(conn, id, a) {
            Ok(aid) => {
                n += 1;
                if let Some((s, _)) = row.score {
                    courses::set_score(conn, aid, Some(s))?;
                }
                for f in &row.files {
                    let path = dir.join(f);
                    let kind = if path.is_dir() { "folder" } else { "file" };
                    if !path.exists() {
                        problem(format!("{}: {f} not found", a.title));
                    } else if let Err(e) =
                        links::add_link(conn, Owner::Assessment(aid), kind, &path, None)
                    {
                        problem(format!("{}: {f}: {e}", a.title));
                    }
                }
            }
            Err(e) => problem(format!("{}: {e}", a.title)),
        }
    }
    added.assessments += n;
    // after the rows, so unmarked ones count as handed in
    if let Err(e) = courses::set_final_grade(conn, id, file.grade.as_deref()) {
        problem(format!("grade: {e}"));
    }
    Ok(())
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
                let id = courses::add_course(&tx, term, &input)?;
                let dir = plan.root.join(&t.folder).join(&c.folder);
                if let Some(file) = read_course_file(&dir) {
                    add_from_file(&tx, id, &code, &dir, &file, &mut added)?;
                }
                id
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
