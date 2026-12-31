//! Handing in an assessment with the right file. The chosen file is checked against the mistakes
//! that cost people marks (another assessment's file, an old version), then copied alone into its
//! own folder. The hand-in browser offers only that copy. Once the student marks it submitted, it is
//! kept as proof of what went in, until a newer one is marked submitted.
//!
//! The copy is a plain file even when the database lock is on: a browser has to read it. It stays
//! on this device (backups and sync carry only the name, time and hash). Removing an assessment
//! leaves its kept copy on disk on purpose: a student's proof is never deleted silently.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::{Connection, params};
use sha2::{Digest as _, Sha256};

use crate::links::{self, Owner};
use crate::{Error, Result, courses};

mod page;
pub use page::{parse_url, same_page, set_url};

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

/// What an assessment knows about its hand-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HandIn {
    pub url: Option<String>,
    /// The file's name and when it went in (`2026-12-23T14:05`).
    pub handed: Option<(String, String)>,
    /// The handed-in file's SHA-256.
    pub sha: Option<String>,
    /// It was submitted again since, not through Bagel: this is not that file.
    pub before: bool,
}

/// A chosen file and what looks wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
    pub warnings: Vec<String>,
}

/// The copy to hand in: the only file in its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub path: PathBuf,
    pub name: String,
    pub sha: String,
    /// The file it was made from, and that file's time and size then.
    pub from: PathBuf,
    was: (Option<SystemTime>, u64),
}

impl Staged {
    /// Whether the original was changed after the copy was made. One that is gone hasn't.
    pub fn outdated(&self) -> bool {
        std::fs::metadata(&self.from).is_ok_and(|m| (m.modified().ok(), m.len()) != self.was)
    }
}

pub fn get(conn: &Connection, id: i64) -> Result<HandIn> {
    Ok(conn.query_row(
        "SELECT submit_url, handed_file, handed_at, handed_sha, handed_before FROM assessments WHERE id = ?1",
        [id],
        |r| {
            Ok(HandIn {
                url: r.get(0)?,
                handed: r.get::<_, Option<String>>(1)?.zip(r.get(2)?),
                sha: r.get(3)?,
                before: r.get(4)?,
            })
        },
    )?)
}

/// Files that could be handed in: linked files, then the newest finished documents in linked
/// folders. Only the assessment's own links, so course notes are never offered.
pub fn candidates(conn: &Connection, id: i64) -> Result<Vec<PathBuf>> {
    let (mut out, mut found) = (Vec::new(), Vec::new());
    for l in links::links(conn, Owner::Assessment(id))? {
        if l.missing {
            continue;
        }
        if l.kind == "file" {
            out.push(l.path);
        } else {
            found.extend(
                links::walk_built(&l.path)
                    .into_iter()
                    .map(|(p, m, built)| (outermost(&l.path, p), m, built))
                    .filter(|(p, _, built)| {
                        let x = ext(p);
                        // code that a program wrote isn't what anyone hands in
                        TYPES.contains(&x.as_str()) || (!built && CODE.contains(&x.as_str()))
                    })
                    .map(|(p, m, _)| (p, m)),
            );
        }
    }
    found.sort_by_key(|(p, m)| (CODE.contains(&ext(p).as_str()), std::cmp::Reverse(*m)));
    out.truncate(MOST);
    for (p, _) in found {
        if out.len() == MOST {
            break; // a data set or a large code project can hold thousands
        }
        if !out.contains(&p) {
            out.push(p);
        }
    }
    Ok(out)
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

/// A course code without its section letters: `COMP1080ABC` → `COMP1080`.
fn base_code(code: &str) -> &str {
    let base = code.trim_end_matches(char::is_alphabetic);
    if base.is_empty() { code } else { base }
}

/// The file's metadata, or why it can't be handed in.
fn ready(path: &Path) -> Result<std::fs::Metadata> {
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
        conn.prepare("SELECT title FROM assessments WHERE handed_sha = ?1 AND id <> ?2 LIMIT 1")?;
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
    warnings.extend(newer(path, modified));
    Ok(Check {
        path: path.to_path_buf(),
        name,
        size: meta.len(),
        modified,
        warnings,
    })
}

/// A newer file of the same type beside it, or a source edited after its PDF was made.
fn newer(path: &Path, modified: SystemTime) -> Vec<String> {
    let mine = ext(path);
    let (mut same, mut source) = (None::<(SystemTime, String)>, None::<(SystemTime, String)>);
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
            *slot = Some((m, name));
        }
    }
    source
        .map(|(_, n)| format!("{n} was edited after this PDF was made. Export the PDF again?"))
        .into_iter()
        .chain(same.map(|(_, n)| format!("There is a newer file in the same folder: {n}.")))
        .collect()
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

/// A file's SHA-256, in lower-case hex.
pub(crate) fn hash(path: &Path) -> Result<String> {
    use std::fmt::Write as _;
    use std::io::Read as _;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    }))
}

/// Where the copy to hand in waits, alone.
fn folder(data_dir: &Path, id: i64) -> PathBuf {
    data_dir.join("hand-in").join(id.to_string())
}

/// Where copies marked submitted are kept, each in a folder named by its hash.
fn kept_folder(data_dir: &Path, id: i64) -> PathBuf {
    data_dir.join("hand-in/kept").join(id.to_string())
}

/// The kept copy of what was handed in, if it is on this device and unchanged.
pub fn kept(data_dir: &Path, id: i64, handed: &HandIn) -> Option<PathBuf> {
    // both can come from another device through sync: only plain file names are looked up
    let name = Path::new(&handed.handed.as_ref()?.0).file_name()?;
    let sha = handed.sha.as_ref()?;
    let p = kept_folder(data_dir, id)
        .join(Path::new(sha).file_name()?)
        .join(name);
    (hash(&p).ok()? == *sha).then_some(p)
}

/// Copies the file, alone, into the assessment's hand-in folder. Later edits to the original don't
/// change what is handed in. An earlier copy there goes only once the new one is complete, and the
/// kept copy of an earlier hand-in is not touched.
pub fn stage(data_dir: &Path, id: i64, file: &Path) -> Result<Staged> {
    // before the copy: a change while it is made shows too
    let meta = ready(file)?;
    let dir = folder(data_dir, id);
    if let (Ok(f), Ok(d)) = (file.canonicalize(), data_dir.join("hand-in").canonicalize())
        && f.starts_with(d)
    {
        return Err(Error::Rule(
            "That is Bagel's own copy of an earlier hand-in. Choose the original file.".into(),
        ));
    }
    let name = file_name(file);
    let incoming = dir.with_extension("new");
    clear(&incoming)?;
    std::fs::create_dir_all(&incoming)?;
    let copied = copy(file, &incoming.join(&name))
        .map_err(|e| Error::file(file, "copied", &e))
        .and_then(|()| hash(&incoming.join(&name)));
    let sha = match copied {
        Ok(sha) => sha,
        Err(e) => {
            let _ = clear(&incoming);
            return Err(e);
        }
    };
    clear(&dir)?;
    std::fs::rename(&incoming, &dir)?;
    Ok(Staged {
        path: dir.join(&name),
        name,
        sha,
        from: file.to_path_buf(),
        was: (meta.modified().ok(), meta.len()),
    })
}

/// "I didn't hand it in": the waiting copy goes. Kept ones stay.
pub fn unstage(data_dir: &Path, id: i64) -> Result<()> {
    Ok(clear(&folder(data_dir, id))?)
}

/// The bytes alone: a file locked in Finder or read-only would give a copy that can't be removed.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut from = std::fs::File::open(from)?;
    std::io::copy(&mut from, &mut std::fs::File::create(to)?)?;
    Ok(())
}

fn clear(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    std::fs::remove_dir_all(dir).or_else(|_| {
        free(dir);
        std::fs::remove_dir_all(dir)
    })
}

/// Takes away what stops a copy from being removed: the lock an older Bagel copied along, and on
/// Windows the read-only mark of a kept one.
fn free(dir: &Path) {
    if cfg!(target_os = "macos") {
        let _ = std::process::Command::new("/usr/bin/chflags")
            .args(["-R", "nouchg"])
            .arg(dir)
            .status();
    }
    #[cfg(windows)]
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if let Ok(mut may) = e.metadata().map(|m| m.permissions()) {
            may.set_readonly(false);
            let _ = std::fs::set_permissions(e.path(), may);
        }
    }
}

/// The student saw the page accept the file: keeps the copy, records it and marks the assessment
/// submitted. One that already has a mark keeps it. Older kept copies go only after the
/// database names the new one, so a failure at any point leaves the record and its file agreeing.
/// Returns where the kept copy is; `staged` may be that copy already, after an Undo.
pub fn record(conn: &Connection, data_dir: &Path, id: i64, staged: &Staged) -> Result<PathBuf> {
    courses::assessment(conn, id)?; // removed meanwhile: nothing is copied
    let before = get(conn, id)?.sha;
    let all = kept_folder(data_dir, id);
    let dir = all.join(&staged.sha);
    let copy = dir.join(&staged.name);
    let good = |p: &Path| hash(p).is_ok_and(|sha| sha == staged.sha);
    if !good(&copy) {
        if !good(&staged.path) {
            return Err(Error::Rule(format!(
                "Bagel's copy of {} was changed or removed. Open the hand-in page again and check which file it shows.",
                staged.name
            )));
        }
        clear(&dir)?; // what an interrupted copy left, or a changed one
        std::fs::create_dir_all(&dir)?;
        self::copy(&staged.path, &copy)?;
        // opened to look at, it can't be saved over by accident
        if let Ok(mut may) = std::fs::metadata(&copy).map(|m| m.permissions()) {
            may.set_readonly(true);
            let _ = std::fs::set_permissions(&copy, may);
        }
    }
    let at = chrono::Local::now().format("%Y-%m-%dT%H:%M").to_string();
    conn.execute(
        "UPDATE assessments SET handed_file = ?2, handed_at = ?3, handed_sha = ?4, handed_before = 0, \
         status = CASE status WHEN 'pending' THEN 'submitted' ELSE status END WHERE id = ?1",
        params![id, staged.name, at, staged.sha],
    )?;
    // recorded: tidying up may fail without harm, the next hand-in does it again
    for e in std::fs::read_dir(&all).into_iter().flatten().flatten() {
        // the one before stays until the next hand-in: Undo goes back to it
        if e.path() != dir && before.as_deref().is_none_or(|sha| e.file_name() != sha) {
            let _ = clear(&e.path());
        }
    }
    let _ = clear(&folder(data_dir, id));
    Ok(copy)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_copies;
