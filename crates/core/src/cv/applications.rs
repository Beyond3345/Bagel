//! Applications: a job or a scholarship with its deadline, the advert, the records and letters it
//! uses, its files and its Spectrum folder.

use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::found;
use super::people::{Letter, load_letters};
use crate::library::opt;
use crate::{Error, Result, dates, links, search};

pub const APPLICATION_KINDS: [&str; 5] = ["job", "internship", "scholarship", "programme", "other"];
pub const APPLICATION_STATUSES: [&str; 5] = [
    "planning",
    "drafting",
    "submitted",
    "successful",
    "unsuccessful",
];

// ---- applications

/// The section an application that succeeded belongs to: words of its name, and the name it gets when
/// there is none.
fn section_for(kind: &str) -> (&'static [&'static str], &'static str) {
    match kind {
        "job" | "internship" => (
            &[
                "experience",
                "employment",
                "經驗",
                "经验",
                "經歷",
                "经历",
                "實習",
                "实习",
            ],
            "Experience",
        ),
        "programme" => (&["education", "學歷", "学历", "教育"], "Education"),
        _ => (
            &[
                "award",
                "scholarship",
                "honour",
                "honor",
                "獎",
                "奖",
                "榮譽",
                "荣誉",
            ],
            "Awards",
        ),
    }
}

/// "Save as CV record": an application that succeeded, in the section for its kind. An award gets the
/// month of the deadline; when a job starts isn't known.
pub fn save_application(conn: &Connection, id: i64) -> Result<i64> {
    let a = application(conn, id)?;
    if a.status != "successful" {
        return Err(Error::Rule(
            "Only a successful application can be saved as a record.".into(),
        ));
    }
    crate::links::atomic(conn, || {
        let (words, name) = section_for(&a.kind);
        let sections = super::sections(conn)?;
        let fits = |s: &&super::Section| {
            let title = s.title.to_lowercase();
            s.kind == "entries" && words.iter().any(|w| title.contains(w))
        };
        let section = match sections.iter().find(fits) {
            Some(s) => s.id,
            None => super::add_section(conn, name, "entries", false)?,
        };
        let same =
            |e: &super::Entry| e.title.eq_ignore_ascii_case(&a.title) && e.place == a.organisation;
        if super::entries(conn, section)?.iter().any(same) {
            return Err(Error::Rule(format!(
                "\u{201c}{}\u{201d} is in your CV already.",
                a.title
            )));
        }
        let month = a.due.as_ref().and_then(|d| d.get(..7)).map(str::to_owned);
        super::add_entry(
            conn,
            section,
            &super::EntryInput {
                title: a.title.clone(),
                place: a.organisation.clone(),
                starts: month.filter(|_| name == "Awards"),
                ..super::EntryInput::default()
            },
        )
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplicationInput {
    /// `job`, `internship`, `scholarship`, `programme` or `other`.
    pub kind: String,
    pub title: String,
    pub organisation: Option<String>,
    /// As typed: `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
    pub due: Option<String>,
    /// The advert, pasted in; the match reads it.
    pub description: Option<String>,
    /// The cover letter's address block, one line each.
    pub recipient: Option<String>,
    /// The cover letter's subject line; blank prints "Application for <title>".
    pub subject: Option<String>,
    pub status: String,
    /// The page to apply on.
    pub url: Option<String>,
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    pub id: i64,
    pub kind: String,
    pub title: String,
    pub organisation: Option<String>,
    /// `YYYY-MM-DDTHH:MM`
    pub due: Option<String>,
    pub description: Option<String>,
    pub recipient: Option<String>,
    pub subject: Option<String>,
    pub status: String,
    pub url: Option<String>,
    pub notes: Option<String>,
    /// The advert's words that don't count in the match.
    pub left_out: Vec<String>,
    /// What its export prints.
    pub print: Printing,
}

/// What an export prints besides the records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Printing {
    /// Dates and the letter's own words in Chinese.
    pub chinese: bool,
    /// The people of the application's letters, as referees.
    pub referees: bool,
}

impl Application {
    pub fn subject_line(&self, chinese: bool) -> String {
        self.subject.clone().unwrap_or_else(|| {
            if chinese {
                format!("申請：{}", self.title)
            } else {
                format!("Application for {}", self.title)
            }
        })
    }

    pub fn due_date(&self) -> Option<NaiveDate> {
        self.due
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok())
    }

    pub fn due_at(&self) -> Option<NaiveDateTime> {
        let due = self.due.as_deref()?;
        NaiveDateTime::parse_from_str(due, "%Y-%m-%dT%H:%M").ok()
    }
}

const APP_COLS: &str = "id, kind, title, organisation, due, description, recipient, subject, status, \
     url, notes, left_out, language, referees";

fn app_row(r: &Row) -> rusqlite::Result<Application> {
    Ok(Application {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        organisation: r.get(3)?,
        due: r.get(4)?,
        description: r.get(5)?,
        recipient: r.get(6)?,
        subject: r.get(7)?,
        status: r.get(8)?,
        url: r.get(9)?,
        notes: r.get(10)?,
        left_out: (r.get::<_, Option<String>>(11)?)
            .map_or_default(|w| w.lines().map(str::to_owned).collect()),
        print: Printing {
            chinese: r.get::<_, Option<String>>(12)?.as_deref() == Some("zh"),
            referees: r.get(13)?,
        },
    })
}

/// Checked values in column order after `id`.
fn app_params(a: &ApplicationInput) -> Result<[Option<String>; 10]> {
    if !APPLICATION_KINDS.contains(&a.kind.as_str()) {
        return Err(Error::Rule(format!(
            "'{}' is not a kind of application. Choose job, internship, scholarship, programme or other.",
            a.kind
        )));
    }
    if !APPLICATION_STATUSES.contains(&a.status.as_str()) {
        return Err(Error::Rule(format!(
            "'{}' is not an application status. Choose planning, drafting, submitted, successful or unsuccessful.",
            a.status
        )));
    }
    let title = a.title.trim();
    if title.is_empty() {
        return Err(Error::Rule(
            "Enter a title, for example Faculty of Engineering Scholarship.".into(),
        ));
    }
    let due = opt(a.due.as_deref())
        .map(|d| dates::parse_due(&d))
        .transpose()?;
    Ok([
        Some(a.kind.clone()),
        Some(title.to_owned()),
        opt(a.organisation.as_deref()),
        due,
        opt(a.description.as_deref()),
        opt(a.recipient.as_deref()),
        opt(a.subject.as_deref()),
        Some(a.status.clone()),
        web_page(a.url.as_deref())?,
        opt(a.notes.as_deref()),
    ])
}

/// The page to apply on, as a browser takes it.
fn web_page(typed: Option<&str>) -> Result<Option<String>> {
    let Some(url) = typed.and_then(crate::links::with_scheme) else {
        return Ok(None);
    };
    let low = url.to_lowercase();
    let rest = (low.strip_prefix("https://")).or_else(|| low.strip_prefix("http://"));
    let host = rest.and_then(|r| r.split(['/', '?', '#']).next());
    if host.is_some_and(|h| h.contains('.')) && !url.contains(char::is_whitespace) {
        return Ok(Some(url));
    }
    Err(Error::Rule(
        "The link must be a web address, for example https://careers.example.com.".into(),
    ))
}

fn index_app(conn: &Connection, id: i64, v: &[Option<String>; 10]) -> Result<()> {
    let text = [&v[1], &v[2]]
        .into_iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    search::index(conn, "application", id, &text.join(" "))
}

pub fn add_application(conn: &Connection, a: &ApplicationInput) -> Result<i64> {
    let v = app_params(a)?;
    let id = crate::db::new_id();
    conn.execute(
        &format!(
            "INSERT INTO applications (id, kind, title, organisation, due, description, recipient, subject, status, url, notes)
             VALUES ({id}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
        ),
        rusqlite::params_from_iter(&v),
    )?;
    index_app(conn, id, &v)?;
    Ok(id)
}

pub fn update_application(conn: &Connection, id: i64, a: &ApplicationInput) -> Result<()> {
    let v = app_params(a)?;
    found(
        conn.execute(
            &format!(
                "UPDATE applications SET kind = ?1, title = ?2, organisation = ?3, due = ?4,
                 description = ?5, recipient = ?6, subject = ?7, status = ?8, url = ?9, notes = ?10
                 WHERE id = {id}"
            ),
            rusqlite::params_from_iter(&v),
        )?,
        "That application",
    )?;
    index_app(conn, id, &v)
}

/// A copy to start the next application from: the same text, records and letters, planning again.
/// Its deadline, files and folder are not copied: they belong to the first one.
pub fn duplicate_application(conn: &Connection, id: i64) -> Result<i64> {
    let a = application(conn, id)?;
    let tx = conn.unchecked_transaction()?;
    let copy = add_application(
        &tx,
        &ApplicationInput {
            kind: a.kind,
            title: format!("{} (copy)", a.title),
            organisation: a.organisation,
            due: None,
            description: a.description,
            recipient: a.recipient,
            subject: a.subject,
            status: "planning".into(),
            url: None, // the first one's page
            notes: a.notes,
        },
    )?;
    set_left_out(&tx, copy, &a.left_out)?;
    set_printing(&tx, copy, a.print)?;
    for entry in application_entries(&tx, id)? {
        include_entry(&tx, copy, entry, true)?;
    }
    for letter in application_letters(&tx, id)? {
        include_letter(&tx, copy, letter.id, true)?;
    }
    tx.commit()?;
    Ok(copy)
}

/// Removes an application with its files and choices. The records and letters stay.
pub fn remove_application(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM applications WHERE id = ?1", [id])?,
        "That application",
    )?;
    Ok(())
}

pub fn application(conn: &Connection, id: i64) -> Result<Application> {
    conn.query_row(
        &format!("SELECT {APP_COLS} FROM applications WHERE id = ?1"),
        [id],
        app_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That application no longer exists.".into()))
}

/// Soonest deadline first; ones with no deadline last.
pub fn applications(conn: &Connection) -> Result<Vec<Application>> {
    let mut st = conn.prepare(&format!(
        "SELECT {APP_COLS} FROM applications ORDER BY due IS NULL, due, id"
    ))?;
    Ok(st
        .query_map([], app_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// For Today: applications still being prepared (planning or drafting) due before `days` days from
/// `from`, the ones already past their deadline first.
pub fn upcoming_deadlines(
    conn: &Connection,
    from: NaiveDate,
    days: u32,
) -> Result<Vec<Application>> {
    let end = from + chrono::Days::new(u64::from(days));
    let mut st = conn.prepare(&format!(
        "SELECT {APP_COLS} FROM applications WHERE status IN ('planning', 'drafting')
           AND due < ?1 ORDER BY due, id"
    ))?;
    Ok(st
        .query_map([end.format("%Y-%m-%d").to_string()], app_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The advert's words that don't count for this application, kept for the next time.
pub fn set_left_out(conn: &Connection, id: i64, words: &[String]) -> Result<()> {
    let words = Some(words.join("\n")).filter(|w| !w.is_empty());
    let done = conn.execute(
        "UPDATE applications SET left_out = ?2 WHERE id = ?1",
        params![id, words],
    )?;
    found(done, "That application")
}

/// What this application's export prints, kept for the next export.
pub fn set_printing(conn: &Connection, id: i64, print: Printing) -> Result<()> {
    let language = print.chinese.then_some("zh");
    let done = conn.execute(
        "UPDATE applications SET language = ?2, referees = ?3 WHERE id = ?1",
        params![id, language, print.referees],
    )?;
    found(done, "That application")
}

/// Changes only an application's status.
pub fn set_application_status(conn: &Connection, id: i64, status: &str) -> Result<()> {
    if !APPLICATION_STATUSES.contains(&status) {
        return Err(Error::Rule(format!(
            "'{status}' is not an application status."
        )));
    }
    let done = conn.execute(
        "UPDATE applications SET status = ?2 WHERE id = ?1",
        params![id, status],
    )?;
    found(done, "That application")
}

// ---- what an application uses

/// Ticks exactly these records for an application and no others.
pub fn include_entries(conn: &Connection, application_id: i64, entries: &[i64]) -> Result<()> {
    crate::links::atomic(conn, || {
        for old in application_entries(conn, application_id)? {
            if !entries.contains(&old) {
                include(conn, application_id, "entry_id", old, false)?;
            }
        }
        for id in entries {
            include(conn, application_id, "entry_id", *id, true)?;
        }
        Ok(())
    })
}

/// Ticks (`true`) or unticks a record for an application. Ticking twice keeps one.
pub fn include_entry(
    conn: &Connection,
    application_id: i64,
    entry_id: i64,
    on: bool,
) -> Result<()> {
    include(conn, application_id, "entry_id", entry_id, on)
}

pub fn include_letter(
    conn: &Connection,
    application_id: i64,
    letter_id: i64,
    on: bool,
) -> Result<()> {
    include(conn, application_id, "letter_id", letter_id, on)
}

fn include(conn: &Connection, application_id: i64, column: &str, id: i64, on: bool) -> Result<()> {
    conn.execute(
        &format!("DELETE FROM application_items WHERE application_id = ?1 AND {column} = ?2"),
        [application_id, id],
    )?;
    if on {
        conn.execute(
            &format!(
                "INSERT INTO application_items (id, application_id, {column}) VALUES (?3, ?1, ?2)"
            ),
            [application_id, id, crate::db::new_id()],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _)
                if f.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY =>
            {
                Error::Rule("That application, record or letter no longer exists.".into())
            }
            e => e.into(),
        })?;
    }
    Ok(())
}

/// The ids of the records ticked for an application.
pub fn application_entries(conn: &Connection, application_id: i64) -> Result<Vec<i64>> {
    let mut st = conn.prepare(
        "SELECT entry_id FROM application_items WHERE application_id = ?1 AND entry_id IS NOT NULL
         ORDER BY rowid",
    )?;
    Ok(st
        .query_map([application_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn application_letters(conn: &Connection, application_id: i64) -> Result<Vec<Letter>> {
    load_letters(
        conn,
        "JOIN application_items i ON i.letter_id = l.id WHERE i.application_id = ?1",
        Some(application_id),
    )
}

/// "Used in": the applications that include a record (`letter = false`) or a letter.
pub fn used_in(conn: &Connection, id: i64, letter: bool) -> Result<Vec<Application>> {
    let column = if letter { "letter_id" } else { "entry_id" };
    let mut st = conn.prepare(&format!(
        "SELECT {APP_COLS} FROM applications WHERE id IN
           (SELECT application_id FROM application_items WHERE {column} = ?1)
         ORDER BY due IS NULL, due, id"
    ))?;
    Ok(st
        .query_map([id], app_row)?
        .collect::<rusqlite::Result<_>>()?)
}

// ---- the Spectrum folder

/// Links the folder an application is typeset in (one per application; a new one replaces it).
/// With sync on, one outside the University folder is kept for this device only, as in
/// `links::relink`: the others have their own.
pub fn set_application_folder(conn: &Connection, application_id: i64, folder: &Path) -> Result<()> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(Error::Rule(format!(
            "The folder {} was not found. Choose it again with Choose folder.",
            folder.display()
        )));
    }
    application(conn, application_id)?;
    // every export says the folder again: a link made anew each time would leave a removed one behind
    if application_folder(conn, application_id)?.as_deref() == Some(folder) {
        return Ok(());
    }
    let stored = links::store_path(conn, folder)?;
    links::atomic(conn, || {
        let linked: Option<i64> = conn
            .query_row(
                "SELECT id FROM links WHERE application_id = ?1",
                [application_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = linked
            && links::is_absolute_anywhere(&stored)
            && crate::sync::is_on(conn)?
        {
            conn.execute("UPDATE links SET spectrum_id = NULL WHERE id = ?1", [id])?;
            return links::set_local_path(conn, id, &stored);
        }
        // another folder is another project: `links::follow_projects` learns which
        let had = conn.execute(
            "UPDATE links SET kind = 'spectrum', path = ?2, spectrum_id = NULL WHERE application_id = ?1",
            params![application_id, stored],
        )?;
        if had == 0 {
            conn.execute(
                "INSERT INTO links (id, application_id, kind, path) VALUES (?3, ?1, 'spectrum', ?2)",
                params![application_id, stored, crate::db::new_id()],
            )?;
        }
        conn.execute(
            "DELETE FROM link_local_paths WHERE link_id IN (SELECT id FROM links WHERE application_id = ?1)",
            [application_id],
        )?;
        // found by its name in search, as on a computer that gets it by sync
        let id = conn.query_row(
            "SELECT id FROM links WHERE application_id = ?1",
            [application_id],
            |r| r.get(0),
        )?;
        links::reindex(conn, id)?;
        Ok(())
    })
}

/// The linked folder, resolved against the base folder. It may since have gone missing.
pub fn application_folder(conn: &Connection, application_id: i64) -> Result<Option<PathBuf>> {
    let row: Option<(String, String, Option<String>)> = conn
        .query_row(
            "SELECT l.kind, l.path, p.path FROM links l
               LEFT JOIN link_local_paths p ON p.link_id = l.id WHERE l.application_id = ?1",
            [application_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    row.map(|(kind, shared, local)| links::place(conn, &kind, &shared, local.as_deref()))
        .transpose()
}

#[cfg(test)]
mod tests;
