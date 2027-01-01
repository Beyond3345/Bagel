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
/// After those: older documents, plain text, pictures, recordings and drawings.
const OTHER: [&str; 36] = [
    "doc", "ppt", "xls", "odt", "odp", "ods", "rtf", "txt", "md", "csv", "rar", "png", "jpg",
    "jpeg", "heic", "gif", "tif", "tiff", "svg", "psd", "ai", "mp4", "mov", "m4v", "avi", "mp3",
    "m4a", "wav", "dwg", "dxf", "step", "stp", "stl", "f3d", "skp", "blend",
];
/// Apple's own documents. Some are saved as a folder that only looks like a file, which a web
/// page can't take; and few markers can open them.
const APPLE: [(&str, &str); 3] = [
    ("pages", "Pages"),
    ("key", "Keynote"),
    ("numbers", "Numbers"),
];
const MOST: usize = 6;
/// Words in the names of files that are about the work, not the work.
const ABOUT: [&str; 9] = [
    "brief",
    "instruction",
    "instructions",
    "rubric",
    "rubrics",
    "marking",
    "template",
    "draft",
    "drafts",
];
/// The same in Chinese, which puts no spaces between words.
const ABOUT_ZH: [&str; 3] = ["題目", "题目", "要求"];
/// What stands before an assignment's number in a file name.
const NUMBERED: [&str; 7] = ["a", "hw", "lab", "assign", "assignment", "homework", "quiz"];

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
        if l.missing || l.kind == links::WEB {
            continue;
        }
        if l.kind == "file" {
            out.push(l.path);
        } else {
            found.extend(
                links::walk_built(&l.path)
                    .into_iter()
                    .map(|(p, m, built)| (outermost(&l.path, p), m, built))
                    // of what a program wrote, only a finished document is what anyone hands in
                    .filter(|(p, _, built)| group(p).is_some_and(|g| g == 0 || !built))
                    .map(|(p, m, _)| (p, m)),
            );
        }
    }
    found.sort_by_key(|(p, m)| (group(p), std::cmp::Reverse(*m)));
    let linked = out.len();
    // a set: a data set or a large code project can hold thousands
    let mut seen: HashSet<_> = out.iter().cloned().collect();
    out.extend(
        found
            .into_iter()
            .map(|(p, _)| p)
            .filter(|p| seen.insert(p.clone())),
    );
    // linked files that fill the list don't hide the newest document of a linked folder
    let newest = out
        .get(linked)
        .filter(|p| linked >= MOST && group(p) == Some(0));
    let newest = newest.cloned();
    let all = out.len();
    out.truncate(MOST);
    out.extend(newest);
    let more = all - out.len();
    Ok((out, more))
}

/// Which of the lists above has this kind of file, the likeliest first.
fn group(p: &Path) -> Option<usize> {
    let x = ext(p);
    [&TYPES[..], &CODE, &OTHER]
        .iter()
        .position(|kinds| kinds.contains(&x.as_str()))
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

/// The words and numbers of a name in lower case, apart where letters meet digits or a capital
/// follows a small letter, each with whether it touches the one before: `HW1_finalBrief` is hw,
/// 1 (touching), final, brief (touching).
fn words(s: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut last = None::<char>;
    for c in links::nfc(s).chars() {
        if !c.is_alphanumeric() {
            last = None;
            continue;
        }
        let new = last.is_none_or(|l| {
            l.is_ascii_digit() != c.is_ascii_digit() || (l.is_lowercase() && c.is_uppercase())
        });
        if new {
            out.push((String::new(), last.is_some()));
        }
        if let Some((word, _)) = out.last_mut() {
            word.extend(c.to_lowercase());
        }
        last = Some(c);
    }
    out
}

/// The word in a file's name that says it is about the work ("Assignment 1 brief"), unless the
/// title has it too.
fn about(stem: &str, title: &str) -> Option<&'static str> {
    let (stem_words, title_words) = (words(stem), words(title));
    let has = |all: &[(String, bool)], w: &str| all.iter().any(|(x, _)| x == w);
    let latin = ABOUT.iter();
    let latin = latin.filter(|w| has(&stem_words, w) && !has(&title_words, w));
    let chinese = ABOUT_ZH.iter();
    let chinese = chinese.filter(|w| links::nfc(stem).contains(**w) && !title.contains(**w));
    latin.chain(chinese).next().copied()
}

/// "A1" or "lab 03" in a file's name, when the title's only number is another one.
fn other_number(stem: &str, title: &str) -> Option<String> {
    let number = |w: &str| w.parse::<u32>().ok().filter(|n| *n < 1000); // not a year or a code
    let title = words(title);
    let mut numbers = title.iter().filter_map(|(w, _)| number(w));
    let (Some(own), None) = (numbers.next(), numbers.next()) else {
        return None;
    };
    let quiz = title.iter().any(|(w, _)| w == "quiz");
    let stem = words(stem);
    let found: Vec<(u32, String)> = (stem.windows(2))
        .filter_map(|pair| {
            let ((before, _), (n, touches)) = (&pair[0], &pair[1]);
            // "q1" is a question of an assignment, but a quiz's own number
            let named = NUMBERED.contains(&before.as_str()) || (quiz && before == "q");
            let one_letter = before.len() == 1; // "a 4 page essay"
            (named && (*touches || !one_letter)).then_some(())?;
            let gap = if *touches { "" } else { " " };
            Some((number(n)?, format!("{before}{gap}{n}")))
        })
        .collect();
    let other = found
        .first()
        .filter(|_| found.iter().all(|(n, _)| *n != own));
    other.map(|(_, text)| text.to_uppercase())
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
    let typed = path
        .file_stem()
        .map_or_default(|s| s.to_string_lossy().into_owned());
    let stem = plain(&typed);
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
    } else if own == 0
        && let Some(number) = other_number(&typed, &a.title)
    {
        warnings.push(format!("The name says {number}, and this is {}.", a.title));
    }
    if let Some(word) = about(&typed, &a.title) {
        warnings.push(format!(
            "The name says \u{201c}{word}\u{201d}. Check that this is your own finished work."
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
    let handed = super::get(conn, id)?;
    if let Some((_, at)) =
        (handed.handed.as_ref()).filter(|_| handed.files.iter().any(|f| f.1 == sha))
    {
        let day = at.split('T').next().unwrap_or(at);
        warnings.push(format!(
            "You already handed in this same file here, on {day}."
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
        if m <= modified || links::scratch(&name) {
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
