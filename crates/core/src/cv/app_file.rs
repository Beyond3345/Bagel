//! `bagel-applications.txt`: applications that an agent or the user wrote down for Bagel to add,
//! one block each. What the preview shows is what adding does; an application Bagel has only gets
//! what it lacks.

use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rusqlite::{Connection, params};

use super::applications::{
    APPLICATION_KINDS, APPLICATION_STATUSES, Application, ApplicationInput, add_application,
    application_entries, applications, include_entry, update_application,
};
use super::files::{FileOwner, MAX_FILE, attach_file};
use crate::dates::{self, Year};
use crate::files::adopt::{listed, read_text, undone};
use crate::links::{atomic, nfc};
use crate::{Error, Result};

pub const APPLICATIONS_FILE: &str = "bagel-applications.txt";

/// One block of the file.
#[derive(Clone, Debug, Default)]
pub struct PlannedApplication {
    pub input: ApplicationInput,
    /// A text file with the advert, and the files to keep inside Bagel, relative to the file.
    advert: Option<String>,
    files: Vec<String>,
    /// Titles of CV records to tick.
    records: Vec<String>,
    problems: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ApplicationsFile {
    dir: PathBuf,
    pub applications: Vec<PlannedApplication>,
    /// Lines that belong to no application.
    pub problems: Vec<String>,
}

/// What adding does with one application.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplicationSeen {
    /// Bagel has it already.
    pub known: bool,
    pub news: Vec<String>,
    pub problems: Vec<String>,
}

/// Reads the file; an error only when nothing in it can be used.
pub fn read_applications(file: &Path) -> Result<ApplicationsFile> {
    let text = read_text(file)
        .unwrap_or_else(|| Err("it isn't there any more".into()))
        .map_err(|why| Error::Rule(format!("This file can't be used: {why}.")))?;
    let mut out = parse_applications(&text);
    out.dir = file.parent().unwrap_or(Path::new("")).to_path_buf();
    if out.applications.is_empty() {
        return Err(Error::Rule(format!(
            "There are no applications in this file. In {APPLICATIONS_FILE} each one starts with a line like \u{201c}title: Faculty Scholarship\u{201d}."
        )));
    }
    Ok(out)
}

/// `key: value` lines; `title:` starts the next application and `#` a comment.
pub fn parse_applications(text: &str) -> ApplicationsFile {
    let mut out = ApplicationsFile::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once([':', '\u{ff1a}']) else {
            let problems = match out.applications.last_mut() {
                Some(a) => &mut a.problems,
                None => &mut out.problems,
            };
            problems.push(format!("unknown line: {line}"));
            continue;
        };
        let (key, value) = (key.trim().to_lowercase(), value.trim());
        if key == "title" && !value.is_empty() {
            out.applications.push(PlannedApplication {
                input: ApplicationInput {
                    kind: "other".into(),
                    title: value.into(),
                    status: "planning".into(),
                    ..ApplicationInput::default()
                },
                ..PlannedApplication::default()
            });
            continue;
        }
        match out.applications.last_mut() {
            Some(a) => a.read(&key, value, line),
            None => out
                .problems
                .push(format!("{line}: this comes before the first title: line")),
        }
    }
    out
}

/// `a; b` → its parts.
fn list(value: &str) -> impl Iterator<Item = String> {
    let parts = value.split(';').map(str::trim);
    parts.filter(|p| !p.is_empty()).map(str::to_owned)
}

impl PlannedApplication {
    fn read(&mut self, key: &str, value: &str, line: &str) {
        let some = || Some(value.to_owned()).filter(|v| !v.is_empty());
        let word = value.to_lowercase();
        match key {
            "kind" | "status" | "deadline" if value.is_empty() => {}
            "kind" if APPLICATION_KINDS.contains(&word.as_str()) => self.input.kind = word,
            "kind" => self.problems.push(format!(
                "kind: {value} is not one of {}",
                APPLICATION_KINDS.join(", ")
            )),
            "status" if APPLICATION_STATUSES.contains(&word.as_str()) => self.input.status = word,
            "status" => self.problems.push(format!(
                "status: {value} is not one of {}",
                APPLICATION_STATUSES.join(", ")
            )),
            "deadline" => match dates::parse_due_in(value, Year::nearest()) {
                Ok(due) => self.input.due = Some(due),
                Err(e) => self.problems.push(format!("deadline: {e}")),
            },
            "organisation" | "organization" => self.input.organisation = some(),
            "to" => {
                let lines: Vec<String> = list(value).collect();
                self.input.recipient = Some(lines.join("\n")).filter(|l| !l.is_empty());
            }
            "subject" => self.input.subject = some(),
            "link" => self.input.url = some(),
            "notes" => self.input.notes = some(),
            "advert" => self.advert = some(),
            "files" => self.files.extend(list(value)),
            "records" => self.records.extend(list(value)),
            _ => self.problems.push(format!("unknown line: {line}")),
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    nfc(a.trim()).to_lowercase() == nfc(b.trim()).to_lowercase()
}

/// Whether `have` is the application `a`: one title, no other organisation, and no deadline of
/// another year's round.
fn is_known(have: &Application, a: &ApplicationInput) -> bool {
    let day = |d: &str| NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok();
    let organisation = match (&have.organisation, &a.organisation) {
        (Some(x), Some(y)) => same(x, y),
        _ => true,
    };
    let round = match (have.due_date(), a.due.as_deref().and_then(day)) {
        (Some(x), Some(y)) => (x - y).num_days().abs() < 180,
        _ => true,
    };
    same(&have.title, &a.title) && organisation && round
}

/// What `add_applications` would do with each, done for real except for copying the files, then
/// taken back.
pub fn preview_applications(
    conn: &Connection,
    file: &ApplicationsFile,
) -> Result<Vec<ApplicationSeen>> {
    let all = vec![true; file.applications.len()];
    undone(conn, || add_all(conn, file, &all, false))
}

/// Adds the applications that are `on`, all or none.
pub fn add_applications(
    conn: &Connection,
    file: &ApplicationsFile,
    on: &[bool],
) -> Result<Vec<ApplicationSeen>> {
    atomic(conn, || add_all(conn, file, on, true))
}

fn add_all(
    conn: &Connection,
    file: &ApplicationsFile,
    on: &[bool],
    copy: bool,
) -> Result<Vec<ApplicationSeen>> {
    // each application in Bagel is one block's at most
    let mut have = applications(conn)?;
    let mut out = Vec::new();
    for (a, _) in file.applications.iter().zip(on).filter(|(_, on)| **on) {
        let at = have.iter().position(|h| is_known(h, &a.input));
        out.push(add_one(
            conn,
            &file.dir,
            a,
            at.map(|i| have.remove(i)),
            copy,
        )?);
    }
    Ok(out)
}

fn add_one(
    conn: &Connection,
    dir: &Path,
    a: &PlannedApplication,
    known: Option<Application>,
    copy: bool,
) -> Result<ApplicationSeen> {
    let mut seen = ApplicationSeen {
        known: known.is_some(),
        news: Vec::new(),
        problems: a.problems.clone(),
    };
    let mut input = a.input.clone();
    if let Some(f) = &a.advert {
        match listed(dir, f).and_then(|p| advert(&p, f)) {
            Ok(text) => input.description = Some(text),
            Err(why) => seen.problems.push(format!("advert: {why}")),
        }
    }
    let id = if let Some(k) = known {
        fill(conn, &k, &input, &mut seen.news)?;
        k.id
    } else {
        for (there, what) in [
            (input.description.is_some(), "the advert"),
            (input.recipient.is_some(), "the cover letter's address"),
        ] {
            if there {
                seen.news.push(what.to_owned());
            }
        }
        add_application(conn, &input)?
    };
    for f in &a.files {
        match attach(conn, id, dir, f, copy) {
            Ok(true) => seen.news.push(f.clone()),
            Ok(false) => {}
            Err(why) => seen.problems.push(why),
        }
    }
    let ticked = application_entries(conn, id)?;
    for title in &a.records {
        match record_named(conn, title)? {
            Ok(entry) if ticked.contains(&entry) => {}
            Ok(entry) => {
                include_entry(conn, id, entry, true)?;
                seen.news.push(format!("CV record {title}"));
            }
            Err(why) => seen.problems.push(why),
        }
    }
    Ok(seen)
}

/// The advert's text. Bagel reads plain text here, not Word files or PDFs.
fn advert(path: &Path, f: &str) -> std::result::Result<String, String> {
    let plain = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt") || e.eq_ignore_ascii_case("md"));
    if !plain {
        return Err(format!("{f} is not a .txt or .md file"));
    }
    let text = read_text(path).unwrap_or_else(|| Err("it isn't there".into()));
    let text = text.map_err(|why| format!("{f}: {why}"))?;
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("{f} is empty"));
    }
    Ok(text.to_owned())
}

/// Gives an application in Bagel what it doesn't have; its status and all that is filled in stay.
fn fill(
    conn: &Connection,
    have: &Application,
    new: &ApplicationInput,
    news: &mut Vec<String>,
) -> Result<()> {
    let mut take = |mine: &Option<String>, theirs: &Option<String>, what: &str| {
        if mine.is_none() && theirs.is_some() {
            news.push(what.to_owned());
            return theirs.clone();
        }
        mine.clone()
    };
    let input = ApplicationInput {
        kind: have.kind.clone(),
        title: have.title.clone(),
        organisation: take(&have.organisation, &new.organisation, "the organisation"),
        due: take(&have.due, &new.due, "the deadline"),
        description: take(&have.description, &new.description, "the advert"),
        recipient: take(
            &have.recipient,
            &new.recipient,
            "the cover letter's address",
        ),
        subject: take(&have.subject, &new.subject, "the subject line"),
        status: have.status.clone(),
        url: take(&have.url, &new.url, "the link"),
        notes: take(&have.notes, &new.notes, "the notes"),
    };
    if news.is_empty() {
        return Ok(());
    }
    update_application(conn, have.id, &input)
}

/// Keeps a listed file inside Bagel; `false` when it is there already. Without `copy` it is only
/// looked at, since files can be large.
fn attach(
    conn: &Connection,
    id: i64,
    dir: &Path,
    f: &str,
    copy: bool,
) -> std::result::Result<bool, String> {
    let path = listed(dir, f)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("{f}: it can't be opened ({e})"))?;
    if meta.is_dir() {
        return Err(format!("{f} is a folder: list the files in it"));
    }
    if meta.len() > MAX_FILE {
        return Err(format!(
            "{f} is larger than 20 MB, the most Bagel keeps inside"
        ));
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let had: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM attachments WHERE application_id = ?1 AND name = ?2 AND length(bytes) = ?3)",
            params![id, name, i64::try_from(meta.len()).unwrap_or(i64::MAX)],
            |r| r.get(0),
        )
        .map_err(|e| Error::from(e).to_string())?;
    if had {
        return Ok(false);
    }
    if copy {
        attach_file(conn, FileOwner::Application(id), &path).map_err(|e| e.to_string())?;
    }
    Ok(true)
}

/// The one CV record with this title, or why there is none to choose.
fn record_named(conn: &Connection, title: &str) -> Result<std::result::Result<i64, String>> {
    let mut st = conn.prepare("SELECT id, title FROM cv_entries")?;
    let all: Vec<(i64, String)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut named = all.iter().filter(|(_, t)| same(t, title));
    Ok(match (named.next(), named.next()) {
        (Some((id, _)), None) => Ok(*id),
        (None, _) => Err(format!("your CV has no record called {title}")),
        _ => Err(format!(
            "your CV has several records called {title}: tick the right one on the application"
        )),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cv::{application, attachments, remove_attachment};
    use crate::db;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bagel-apps-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Faculty")).unwrap();
        std::fs::write(dir.join("Faculty/advert.txt"), "Leadership and grades").unwrap();
        std::fs::write(dir.join("Faculty/Cover letter.pdf"), b"letter").unwrap();
        dir
    }

    const TEXT: &str = "# from the emails\ntitle: Faculty Scholarship\nkind: scholarship\n\
        organisation: Faculty of Engineering\ndeadline: 2025-10-01 17:00\nstatus: Submitted\n\
        to: Dr A. Example; Faculty Office\nadvert: Faculty/advert.txt\n\
        files: Faculty/Cover letter.pdf; Faculty/lost.pdf; ../secret.txt; Faculty\n\
        records: Robot team; Nothing like it\n\ntitle：Summer Intern\nkind: internship\nstatus: maybe\nsalary: 5\n";

    fn read(dir: &Path, text: &str) -> ApplicationsFile {
        std::fs::write(dir.join(APPLICATIONS_FILE), text).unwrap();
        read_applications(&dir.join(APPLICATIONS_FILE)).unwrap()
    }

    #[test]
    fn applications_are_shown_then_added_as_shown() {
        let dir = folder("add");
        let c = db::open_in_memory().unwrap();
        let s = crate::cv::add_section(&c, "Projects", "entries", false).unwrap();
        c.execute(
            "INSERT INTO cv_entries (id, section_id, title) VALUES (7, ?1, 'Robot team')",
            [s],
        )
        .unwrap();
        let file = read(&dir, TEXT);
        let shown = preview_applications(&c, &file).unwrap();
        assert!(applications(&c).unwrap().is_empty(), "looking adds nothing");
        assert_eq!(shown[0].problems.len(), 4, "{:?}", shown[0].problems);
        assert_eq!(shown[1].problems.len(), 2, "{:?}", shown[1].problems);

        assert_eq!(add_applications(&c, &file, &[true, true]).unwrap(), shown);
        let all = applications(&c).unwrap();
        let a = &all[0];
        assert_eq!(
            (a.kind.as_str(), a.status.as_str()),
            ("scholarship", "submitted")
        );
        assert_eq!(a.due.as_deref(), Some("2025-10-01T17:00"));
        assert_eq!(
            a.recipient.as_deref(),
            Some("Dr A. Example\nFaculty Office")
        );
        assert_eq!(a.description.as_deref(), Some("Leadership and grades"));
        assert_eq!(application_entries(&c, a.id).unwrap(), [7]);
        let files = attachments(&c, FileOwner::Application(a.id)).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!((all.len(), all[1].status.as_str()), (2, "planning"));
    }

    #[test]
    fn a_second_time_only_adds_what_is_missing() {
        let dir = folder("again");
        let c = db::open_in_memory().unwrap();
        let file = read(&dir, TEXT);
        add_applications(&c, &file, &[true, false]).unwrap();
        let a = applications(&c).unwrap().remove(0);
        // changed in Bagel since: it stays; a file and a date that are gone come back
        let own = attachments(&c, FileOwner::Application(a.id)).unwrap()[0].id;
        remove_attachment(&c, own).unwrap();
        c.execute("UPDATE applications SET status = 'successful', organisation = 'faculty of engineering', due = NULL", [])
            .unwrap();
        let seen = &add_applications(&c, &file, &[true, false]).unwrap()[0];
        assert!(seen.known);
        assert_eq!(seen.news, ["the deadline", "Faculty/Cover letter.pdf"]);
        let again = &preview_applications(&c, &file).unwrap()[0];
        assert!(again.news.is_empty(), "{:?}", again.news);
        assert_eq!(application(&c, a.id).unwrap().status, "successful");
        // the same scholarship of another year is another application
        let next = read(&dir, &TEXT.replace("2025-10-01", "2026-10-01"));
        assert!(!preview_applications(&c, &next).unwrap()[0].known);
    }

    #[test]
    fn a_file_without_applications_says_so() {
        let dir = folder("none");
        std::fs::write(dir.join("x.txt"), "name: my cv\n").unwrap();
        let e = read_applications(&dir.join("x.txt"))
            .unwrap_err()
            .to_string();
        assert!(e.contains("title:"), "{e}");
    }
}
