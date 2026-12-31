//! Which file: what an assessment's links offer, and what looks wrong with the chosen one.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::{Connection, params};

use super::{file_name, hash};
use crate::links::{self, Owner};
use crate::{Error, Result, courses};

/// What a linked folder is searched for: finished documents and archives first, then code.
const TYPES: [&str; 12] = [
    "pdf", "docx", "pptx", "xlsx", "zip", "7z", "tar", "gz", "ipynb", "pages", "key", "numbers",
];
const CODE: [&str; 25] = [
    "py", "java", "c", "cpp", "cc", "h", "hpp", "m", "r", "rmd", "sql", "js", "jsx", "ts", "tsx",
    "html", "css", "cs", "go", "rs", "kt", "swift", "php", "rb", "sh",
];
/// Apple's own documents. Some are saved as a folder that only looks like a file, which a web
/// page can't take; and few markers can open them.
const APPLE: [(&str, &str); 3] = [
    ("pages", "Pages"),
    ("key", "Keynote"),
    ("numbers", "Numbers"),
];
const MOST: usize = 6;

/// A chosen file and what looks wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
    pub warnings: Vec<String>,
    /// The newer file beside it that the last warning is about.
    newer: Option<PathBuf>,
}

impl Check {
    /// Its warnings when all of `chosen` go in together: a newer file that goes in too is no
    /// sign of an old version.
    pub fn warnings_among(&self, chosen: &[Self]) -> &[String] {
        let both = (self.newer.as_ref()).is_some_and(|n| chosen.iter().any(|c| c.path == *n));
        &self.warnings[..self.warnings.len() - usize::from(both)]
    }
}

/// Files that could be handed in: linked files, then the newest finished documents in linked
/// folders. Only the assessment's own links, so course notes are never offered.
pub fn candidates(conn: &Connection, id: i64) -> Result<(Vec<PathBuf>, usize)> {
    let (mut out, mut found) = (Vec::new(), Vec::new());
    for l in links::links(conn, Owner::Assessment(id))? {
        if l.missing {
            continue;
        }
        if l.kind == "file" {
            out.push(l.path);
        } else {
            found.extend(
                links::walk(&l.path)
                    .into_iter()
                    .map(|(p, m)| (outermost(&l.path, p), m))
                    .filter(|(p, _)| {
                        let x = ext(p);
                        (TYPES.contains(&x.as_str()) || CODE.contains(&x.as_str()))
                            && !scratch(&file_name(p))
                    }),
            );
        }
    }
    found.sort_by_key(|(p, m)| (CODE.contains(&ext(p).as_str()), std::cmp::Reverse(*m)));
    // a set: a data set or a large code project can hold thousands
    let mut seen: HashSet<_> = out.iter().cloned().collect();
    out.extend(
        found
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| seen.insert(p.clone())),
    );
    let more = out.len().saturating_sub(MOST);
    out.truncate(MOST);
    Ok((out, more))
}

/// The Apple document saved as a folder that `file` is a part of, or `file` itself.
fn outermost(root: &Path, file: PathBuf) -> PathBuf {
    file.ancestors()
        .skip(1)
        .take_while(|a| a.starts_with(root))
        .filter(|a| apple(a).is_some())
        .last()
        .map(Path::to_path_buf)
        .unwrap_or(file)
}

/// The app that makes this kind of file, for Pages, Keynote and Numbers.
fn apple(p: &Path) -> Option<&'static str> {
    let x = ext(p);
    APPLE.iter().find(|(e, _)| *e == x).map(|(_, app)| *app)
}

fn ext(p: &Path) -> String {
    p.extension()
        .map_or_default(|e| e.to_string_lossy().to_lowercase())
}

/// Office's lock files (`~$report.docx`) and the system's own.
fn scratch(name: &str) -> bool {
    name.starts_with(['.', '~'])
}

/// Letters in lower case and whole numbers between bars, so "Assignment 1" and `assignment_01`
/// compare equal, while "assignment1" is not in "assignment12".
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut number = String::new();
    for c in links::nfc(s).chars().chain([' ']) {
        if c.is_ascii_digit() {
            number.push(c);
            continue;
        }
        if !number.is_empty() {
            out.extend(["|", number.trim_start_matches('0'), "|"]);
            number.clear();
        }
        out.extend(c.to_lowercase().filter(|c| c.is_alphanumeric()));
    }
    out
}

/// How much of `title` the file's `plain` name matches: 0 when it doesn't name it. Very short
/// titles ("Test") are found in too many names to mean anything.
fn names(file: &str, title: &str) -> usize {
    let title = plain(title);
    if title.len() >= 5 && file.contains(&title) {
        title.len()
    } else {
        0
    }
}

/// A course code without its section letters: `COMP1080ABC` → `COMP1080`.
fn base_code(code: &str) -> &str {
    let base = code.trim_end_matches(char::is_alphabetic);
    if base.is_empty() { code } else { base }
}

/// The file's metadata, or why it can't be handed in.
pub(super) fn ready(path: &Path) -> Result<std::fs::Metadata> {
    if path.is_dir() {
        let name = file_name(path);
        return Err(Error::Rule(apple(path).map_or_else(
            || format!("{name} is a folder. Compress it to a .zip file, then choose that."),
            |app| {
                format!(
                    "{name} is saved as a folder, which a web page can't take. In {app}, choose File › Export To › PDF, then hand in the PDF."
                )
            },
        )));
    }
    let meta = std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_file)
        .ok_or_else(|| {
            Error::Rule(format!(
                "The file {} was not found. Choose it again.",
                path.display()
            ))
        })?;
    if meta.len() == 0 {
        return Err(Error::Rule(format!(
            "{} is empty (0 bytes). Choose the finished file.",
            file_name(path)
        )));
    }
    Ok(meta)
}

/// Looks at a chosen file. A missing or empty file is refused; anything else suspicious is a
/// warning, since file names are the student's own.
pub fn check(conn: &Connection, id: i64, path: &Path) -> Result<Check> {
    let meta = ready(path)?;
    let name = file_name(path);
    let modified = meta.modified()?;
    let mut warnings = Vec::new();

    let a = courses::assessment(conn, id)?;
    let course = courses::course(conn, a.course_id)?;
    let stem = plain(
        &path
            .file_stem()
            .map_or_default(|s| s.to_string_lossy().into_owned()),
    );
    let own = names(&stem, &a.title);
    // the longest title wins: "Report draft.pdf" is for "Report draft", not "Report"
    if let Some(other) = courses::assessments(conn, a.course_id)?
        .iter()
        .filter(|o| o.id != id && names(&stem, &o.title) > own)
        .max_by_key(|o| names(&stem, &o.title))
    {
        warnings.push(format!(
            "The name matches {}, not {}.",
            other.title, a.title
        ));
    }
    if course.is_project() || names(&stem, base_code(&course.code)) == 0 {
        let mut st = conn.prepare("SELECT DISTINCT code FROM courses WHERE kind = 'course'")?;
        let codes: Vec<String> = st
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if let Some(code) = codes.iter().find(|c| names(&stem, base_code(c)) > 0) {
            warnings.push(format!("The name mentions {code}, not {}.", course.short()));
        }
    }
    let sha = hash(path)?;
    let mut st =
        conn.prepare("SELECT title FROM assessments WHERE (handed_sha = ?1 OR instr(handed_files, ?1)) AND id <> ?2 LIMIT 1")?;
    if let Some(title) = st
        .query_map(params![sha, id], |r| r.get::<_, String>(0))?
        .next()
    {
        warnings.push(format!(
            "You already handed in this same file for {}.",
            title?
        ));
    }
    if let Some(app) = apple(path) {
        warnings.push(format!(
            "Only {app} opens this file. Unless the assignment asks for it, export a PDF (File › Export To › PDF) and hand that in."
        ));
    }
    let (source, newer) = newer(path, modified);
    warnings.extend(
        source.map(|n| format!("{n} was edited after this PDF was made. Export the PDF again?")),
    );
    warnings.extend(newer.as_ref().map(|n| {
        format!(
            "There is a newer file in the same folder: {}.",
            file_name(n)
        )
    }));
    Ok(Check {
        path: path.to_path_buf(),
        name,
        size: meta.len(),
        modified,
        warnings,
        newer,
    })
}

/// A source edited after its PDF was made, and a newer file of the same type beside it.
fn newer(path: &Path, modified: SystemTime) -> (Option<String>, Option<PathBuf>) {
    let mine = ext(path);
    let (mut same, mut source) = (None::<(SystemTime, PathBuf)>, None::<(SystemTime, PathBuf)>);
    let dir = path.parent().and_then(|d| std::fs::read_dir(d).ok());
    for e in dir.into_iter().flatten().flatten() {
        let p = e.path();
        let Some(m) = e
            .metadata()
            .ok()
            .filter(std::fs::Metadata::is_file)
            .and_then(|m| m.modified().ok())
        else {
            continue;
        };
        let (name, x) = (file_name(&p), ext(&p));
        if m <= modified || scratch(&name) {
            continue;
        }
        let is_source = mine == "pdf"
            && (["tex", "typ"].contains(&x.as_str())
                || (["docx", "pages"].contains(&x.as_str()) && p.file_stem() == path.file_stem()));
        let slot = if x == mine {
            &mut same
        } else if is_source {
            &mut source
        } else {
            continue;
        };
        if slot.as_ref().is_none_or(|(t, _)| m > *t) {
            *slot = Some((m, p));
        }
    }
    (source.map(|(_, p)| file_name(&p)), same.map(|(_, p)| p))
}
