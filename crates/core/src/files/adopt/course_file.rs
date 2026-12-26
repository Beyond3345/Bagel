//! `bagel-course.txt`: what an agent or the user writes in a course folder for the import.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::Added;
use crate::courses::{self, Assessment, AssessmentInput};
use crate::dates::Year;
use crate::links::{self, Owner};
use crate::{Error, Result};

/// The file an agent or the user writes in a course folder before the import
/// (docs/agent-folder-guide.md): `key: value` lines, then the assessment table.
pub const COURSE_FILE: &str = "bagel-course.txt";

/// What `bagel-course.txt` says.
#[derive(Clone, Debug, Default)]
pub struct CourseFile {
    pub name: Option<String>,
    pub credits: Option<f64>,
    /// As written: `85`, `85%`, `3.7` or `A-`, read with the grading system at import.
    pub target: Option<String>,
    /// The final grade, when the course is over.
    pub grade: Option<String>,
    pub rows: Vec<FileRow>,
    /// Lines that couldn't be read, shown before importing.
    pub problems: Vec<String>,
    /// The file is there but nothing in it could be read, and why.
    pub unreadable: Option<String>,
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

/// "Quiz 1 (10%, 2025-10-01, 8/10)".
impl std::fmt::Display for FileRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let a = &self.assessment;
        write!(f, "{} ({}%, {}", a.title, a.weight, a.due)?;
        if let Some((s, m)) = self.score {
            write!(f, ", {s}/{m}")?;
        }
        write!(f, ")")
    }
}

/// `8/10` → (8, 10).
fn score_cell(cell: &str) -> Option<(f64, f64)> {
    let (s, m) = cell.split_once('/')?;
    let (s, m) = (s.trim().parse::<f64>().ok()?, m.trim().parse::<f64>().ok()?);
    (m > 0.0 && (0.0..=m).contains(&s)).then_some((s, m))
}

/// Reads a course file's text. Lines starting with `#` are comments. `year` is for dates without one.
pub fn parse_course_file(text: &str, year: Year) -> CourseFile {
    let mut f = CourseFile::default();
    for line in text.lines().map(str::trim) {
        // also the `|---|---|` under a Markdown table's header
        let ruler = line.contains('-') && line.trim_matches(['|', '-', ':', ' ', '\t']).is_empty();
        if line.is_empty() || line.starts_with('#') || ruler {
            continue;
        }
        if !line.contains('|')
            && !line.contains('\t')
            && let Some((key, value)) = line.split_once(':')
        {
            let value = value.trim().to_owned();
            match key.trim().to_lowercase().as_str() {
                "name" => f.name = Some(value).filter(|v| !v.is_empty()),
                "credits" => match crate::grades::parse_credits(&value) {
                    Ok(n) => f.credits = Some(n),
                    Err(_) => f
                        .problems
                        .push(format!("credits: {value} is not a number above 0")),
                },
                "target" => f.target = Some(value).filter(|v| !v.is_empty()),
                "grade" => f.grade = Some(value).filter(|v| !v.is_empty()),
                _ => f.problems.push(format!("unknown line: {line}")),
            }
            continue;
        }
        match crate::import::parse_row(line, year) {
            Some(Ok(mut a)) => {
                if a.due.is_empty() {
                    f.problems
                        .push(format!("{}: no due date (YYYY-MM-DD)", a.title));
                    continue;
                }
                let cells = crate::import::split_cells(line, year);
                let score = cells.iter().copied().find_map(score_cell);
                a.max_score = score.map(|(_, m)| m);
                // after the title, a cell that isn't a weight, date, time or score lists files
                // (one may have the title's own name)
                let files = cells
                    .into_iter()
                    .skip_while(|c| *c != a.title)
                    .skip(1)
                    .filter(|c| {
                        !c.ends_with('%')
                            && crate::import::parse_date(c, year).is_none()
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

/// The folder's `bagel-course.txt`, or `None` when it has none. One that is there but can't be
/// read says why: skipping it silently would lose the course's marks.
pub fn read_course_file(dir: &Path, year: Year) -> Option<CourseFile> {
    let why = match std::fs::read(dir.join(COURSE_FILE)) {
        Ok(bytes) => match decode(&bytes) {
            Some(text) => return Some(parse_course_file(&text, year)),
            None => "it isn't UTF-8 text. Save it again as UTF-8".to_owned(),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => format!("it couldn't be opened ({e})"),
    };
    Some(CourseFile {
        problems: vec![format!("{COURSE_FILE}: {why}")],
        unreadable: Some(why),
        ..CourseFile::default()
    })
}

/// UTF-8, or UTF-16 with its mark, as Notepad saves "Unicode" text.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|p| unit(*p)).collect();
        String::from_utf16(&units).ok().filter(|_| odd.is_empty())
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// Each row of the file with the course's assessment of the same title, when it has one.
fn matched_rows(
    conn: &Connection,
    course_id: i64,
    file: &CourseFile,
) -> Result<Vec<Option<Assessment>>> {
    let key = |s: &str| s.trim().to_lowercase();
    let mut have = courses::assessments(conn, course_id)?;
    Ok(file
        .rows
        .iter()
        .map(|r| {
            let i = have
                .iter()
                .position(|a| key(&a.title) == key(&r.assessment.title))?;
            // taken out, so a second "Quiz" in the file meets the second one here
            Some(have.remove(i))
        })
        .collect())
}

/// Adds what a course doesn't have yet from its file: the target, the final grade, assessments
/// with their marks and files, and marks for assessments without one. Nothing the user has is
/// changed, except that a final grade counts unfinished work as handed in. A row Bagel refuses (weights over 100%, a bad date) is skipped and listed, not fatal.
pub(super) fn add_from_file(
    conn: &Connection,
    id: i64,
    dir: &Path,
    file: &CourseFile,
    added: &mut Added,
) -> Result<()> {
    let course = courses::course(conn, id)?;
    let bands = crate::study::bands(conn)?;
    let mut problems = Vec::new();
    let mut problem = |what: String| problems.push(format!("{}: {what}", course.code));
    for p in &file.problems {
        problem(p.clone());
    }
    if let Some(t) = file.target.as_ref().filter(|_| course.target.is_none()) {
        match crate::grades::parse_target(t, &bands) {
            Ok(target) => {
                conn.execute(
                    "UPDATE courses SET target = ?2 WHERE id = ?1",
                    rusqlite::params![id, target],
                )?;
                added.targets += 1;
                added.news.push(format!("target {t}"));
            }
            Err(e) => problem(format!("target {t}: {e}")),
        }
    }
    let known = matched_rows(conn, id, file)?;
    for (row, known) in file.rows.iter().zip(known) {
        let title = &row.assessment.title;
        let had = known.is_some();
        let score = row
            .score
            .filter(|_| known.as_ref().is_none_or(|k| k.score.is_none()));
        let aid = match known {
            Some(k) => k.id,
            None => match courses::add_assessment(conn, id, &row.assessment) {
                Ok(aid) => {
                    added.assessments += 1;
                    added.news.push(row.to_string());
                    if course.grade.is_some() {
                        // the course is over: new work counts as handed in, the user's own stays
                        courses::set_status(conn, aid, "submitted")?;
                    }
                    aid
                }
                Err(e) => {
                    problem(format!("{title}: {e}"));
                    continue;
                }
            },
        };
        if let Some((s, max)) = score {
            conn.execute(
                "UPDATE assessments SET max_score = ?2 WHERE id = ?1",
                rusqlite::params![aid, max],
            )?;
            courses::set_score(conn, aid, Some(s))?;
            if had {
                added.marks += 1;
                added.news.push(format!("mark {s}/{max} for {title}"));
            }
        }
        for f in &row.files {
            let path = dir.join(f);
            let kind = if path.is_dir() { "folder" } else { "file" };
            if !path.exists() {
                problem(format!("{title}: {f} not found"));
                continue;
            }
            match links::add_link(conn, Owner::Assessment(aid), kind, &path, None) {
                Ok(_) => {
                    added.files += 1;
                    if had {
                        added.news.push(format!("{f} for {title}"));
                    }
                }
                // for one already in Bagel this only says it is linked
                Err(e) if !had => problem(format!("{title}: {f}: {e}")),
                Err(_) => {}
            }
        }
    }
    // after the rows, so unmarked ones count as handed in; the grade the course has wins
    if let Some(g) = file.grade.as_ref().filter(|_| course.grade.is_none()) {
        match courses::set_final_grade(conn, id, Some(g)) {
            Ok(()) => {
                added.grades += 1;
                added.news.push(format!(
                    "final grade {g} (marks unfinished assessments as handed in)"
                ));
            }
            Err(e) => problem(format!("grade: {e}")),
        }
    }
    added.problems.extend(problems);
    Ok(())
}

/// For a date without a year in this course's file: the course may be over by now.
pub(super) fn years(conn: &Connection, course_id: i64) -> Result<Year> {
    Ok(courses::without_year(conn, course_id)?.unwrap_or_else(Year::nearest))
}

/// An organised course's folder and its `bagel-course.txt`, or why it can't be used.
pub fn file_of(conn: &Connection, course_id: i64) -> Result<(PathBuf, CourseFile)> {
    let dir = crate::files::course_dir(conn, course_id)?;
    let year = years(conn, course_id)?;
    let Some((dir, file)) = dir.and_then(|d| read_course_file(&d, year).map(|f| (d, f))) else {
        return Err(Error::Rule(format!(
            "There is no {COURSE_FILE} in this course's folder."
        )));
    };
    if let Some(why) = &file.unreadable {
        return Err(Error::Rule(format!("{COURSE_FILE} can't be used: {why}.")));
    }
    Ok((dir, file))
}

/// What `file` would add to a course: added for real, then taken back, so it can't differ from
/// what `import` and `reread` do.
pub fn look(conn: &Connection, course_id: i64, dir: &Path, file: &CourseFile) -> Result<Added> {
    let mut added = Added::default();
    conn.execute_batch("SAVEPOINT bagel_look")?;
    let r = add_from_file(conn, course_id, dir, file, &mut added);
    conn.execute_batch("ROLLBACK TO bagel_look; RELEASE bagel_look")?;
    r.map(|()| added)
}

/// Reads an organised course's `bagel-course.txt` again and adds what is new in it. Assessments
/// are matched by title, so one renamed in Bagel comes back: ask first (`look`).
pub fn reread(conn: &Connection, course_id: i64) -> Result<Added> {
    let (dir, file) = file_of(conn, course_id)?;
    let mut added = Added::default();
    links::atomic(conn, || {
        add_from_file(conn, course_id, &dir, &file, &mut added)
    })?;
    Ok(added)
}
