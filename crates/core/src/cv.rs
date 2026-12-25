//! The CV: your profile and contact lines, sections in a main or side column, records with stacked
//! earlier roles, rated skills and languages. Bagel records it; Spectrum typesets it from a style
//! (`export`). Applications are in `applications`; referees and letters in `people`.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::courses::unique;
use crate::library::opt;
use crate::{Error, Result};

mod applications;
mod entries;
mod export;
mod files;
mod import;
mod matching;
mod months;
mod people;

pub use applications::{
    APPLICATION_KINDS, APPLICATION_STATUSES, Application, ApplicationInput, add_application,
    application, application_entries, application_folder, application_letters, applications,
    duplicate_application, include_entry, include_letter, remove_application,
    set_application_folder, upcoming_deadlines, update_application, used_in,
};
pub use entries::{
    Entry, EntryInput, EntryLink, add_entry, add_role, entries, entry, move_entry, remove_entry,
    roles, save_assessment, update_entry,
};
pub use export::{
    DATA_LATEX, DATA_TYPST, DocSection, Document, Export, Format, LetterParts, document, export,
    suggest_folder,
};
pub use files::{
    Attachment, FileOwner, MAX_FILE, attach_file, attach_files, attachments, clear_copies,
    remove_attachment, write_attachment,
};
pub use import::{
    ImportReport, Imported, ImportedRecord, add_imported, already_there, parse_file, parse_text,
};
pub use matching::{Match, Scored, Tier, advert_keywords, match_records};
pub use people::{
    LETTER_STATUSES, Letter, LetterInput, Person, PersonInput, add_letter, add_person, letter,
    letters, people, person, remove_letter, remove_person, update_letter, update_person,
};

pub const CONTACT_KINDS: [&str; 3] = ["email", "phone", "link"];
pub const SECTION_KINDS: [&str; 2] = ["entries", "skills"];

// ---- profile

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    /// The name in a second script: 陳大文.
    pub name_alt: Option<String>,
    pub headline: Option<String>,
    pub summary: Option<String>,
    pub has_photo: bool,
}

/// The letterhead; `None` until it is first saved.
pub fn profile(conn: &Connection) -> Result<Option<Profile>> {
    Ok(conn
        .query_row(
            "SELECT name, name_alt, headline, summary, photo IS NOT NULL FROM cv_profile WHERE id = 1",
            [],
            |r| {
                Ok(Profile {
                    name: r.get(0)?,
                    name_alt: r.get(1)?,
                    headline: r.get(2)?,
                    summary: r.get(3)?,
                    has_photo: r.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Saves the letterhead text. The photo is kept; it changes only through `set_photo`.
pub fn set_profile(conn: &Connection, p: &Profile) -> Result<()> {
    let name = p.name.trim();
    if name.is_empty() {
        return Err(Error::Rule(
            "Enter your name as it should print on the CV.".into(),
        ));
    }
    conn.execute(
        "INSERT INTO cv_profile (id, name, name_alt, headline, summary) VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET name = ?1, name_alt = ?2, headline = ?3, summary = ?4",
        params![
            name,
            opt(p.name_alt.as_deref()),
            opt(p.headline.as_deref()),
            opt(p.summary.as_deref())
        ],
    )?;
    Ok(())
}

/// Reads a JPEG or PNG into the profile; `None` removes the photo.
pub fn set_photo(conn: &Connection, file: Option<&Path>) -> Result<()> {
    let bytes = match file {
        Some(path) => {
            let bytes = std::fs::read(path)?;
            if photo_extension(&bytes).is_none() {
                return Err(Error::Rule(
                    "The photo must be a JPEG or PNG file. Save it as one and choose it again."
                        .into(),
                ));
            }
            Some(bytes)
        }
        None => None,
    };
    if conn.execute("UPDATE cv_profile SET photo = ?1 WHERE id = 1", [bytes])? == 0 {
        return Err(Error::Rule(
            "Save your name in the profile first, then add the photo.".into(),
        ));
    }
    Ok(())
}

pub fn photo(conn: &Connection) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row("SELECT photo FROM cv_profile WHERE id = 1", [], |r| {
            r.get(0)
        })
        .optional()?
        .flatten())
}

/// `jpg` or `png` from the file's first bytes.
pub(crate) fn photo_extension(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else {
        None
    }
}

// ---- contacts

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub id: i64,
    /// `email`, `phone` or `link`: the style picks the icon.
    pub kind: String,
    /// What prints: `taiman@example.com`.
    pub label: String,
    /// Where it points; `None` means `mailto:` or `tel:` from the label, or the label itself.
    pub url: Option<String>,
}

impl Contact {
    pub fn href(&self) -> String {
        if let Some(url) = &self.url {
            return with_scheme(url);
        }
        match self.kind.as_str() {
            "email" => format!("mailto:{}", self.label),
            "phone" => format!(
                "tel:{}",
                self.label
                    .chars()
                    .filter(|c| c.is_ascii_digit() || *c == '+')
                    .collect::<String>()
            ),
            _ => with_scheme(&self.label),
        }
    }
}

/// A web address typed without `https://` gets it, or the link is dead in the PDF.
pub(crate) fn with_scheme(url: &str) -> String {
    let url = url.trim();
    if url.is_empty()
        || url.contains("://")
        || url.starts_with("mailto:")
        || url.starts_with("tel:")
    {
        url.to_owned()
    } else {
        format!("https://{url}")
    }
}

fn check_contact(kind: &str, label: &str) -> Result<()> {
    if !CONTACT_KINDS.contains(&kind) {
        return Err(Error::Rule(format!(
            "'{kind}' is not a kind of contact line. Choose email, phone or link."
        )));
    }
    if label.trim().is_empty() {
        return Err(Error::Rule(
            "Enter what the contact line should show, for example your email address.".into(),
        ));
    }
    Ok(())
}

pub fn add_contact(conn: &Connection, kind: &str, label: &str, url: Option<&str>) -> Result<i64> {
    check_contact(kind, label)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_contacts (id, kind, label, url, sort)
         VALUES (?4, ?1, ?2, ?3, (SELECT coalesce(max(sort), 0) + 1 FROM cv_contacts))",
        params![kind, label.trim(), opt(url), new_id],
    )?;
    Ok(new_id)
}

pub fn update_contact(
    conn: &Connection,
    id: i64,
    kind: &str,
    label: &str,
    url: Option<&str>,
) -> Result<()> {
    check_contact(kind, label)?;
    found(
        conn.execute(
            "UPDATE cv_contacts SET kind = ?2, label = ?3, url = ?4 WHERE id = ?1",
            params![id, kind, label.trim(), opt(url)],
        )?,
        "That contact line",
    )
}

pub fn remove_contact(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM cv_contacts WHERE id = ?1", [id])?,
        "That contact line",
    )
}

pub fn contacts(conn: &Connection) -> Result<Vec<Contact>> {
    let mut st = conn.prepare("SELECT id, kind, label, url FROM cv_contacts ORDER BY sort, id")?;
    Ok(st
        .query_map([], |r| {
            Ok(Contact {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                url: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn reorder_contacts(conn: &Connection, ids: &[i64]) -> Result<()> {
    reorder(conn, "cv_contacts", ids)
}

// ---- sections

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub id: i64,
    pub title: String,
    /// `entries` (records) or `skills` (skills and languages).
    pub kind: String,
    /// The narrow column of a two-column style.
    pub side: bool,
}

pub fn add_section(conn: &Connection, title: &str, kind: &str, side: bool) -> Result<i64> {
    let title = check_section_title(title)?;
    if !SECTION_KINDS.contains(&kind) {
        return Err(Error::Rule(format!(
            "'{kind}' is not a kind of section. Choose records or skills."
        )));
    }
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_sections (id, title, kind, side, sort)
         VALUES (?4, ?1, ?2, ?3, (SELECT coalesce(max(sort), 0) + 1 FROM cv_sections))",
        params![title, kind, side, new_id],
    )
    .map_err(|e| unique(e, &format!("There is already a section called {title}.")))?;
    Ok(new_id)
}

/// Renames a section or moves it between the main and side column. Its kind stays.
pub fn update_section(conn: &Connection, id: i64, title: &str, side: bool) -> Result<()> {
    let title = check_section_title(title)?;
    let n = conn
        .execute(
            "UPDATE cv_sections SET title = ?2, side = ?3 WHERE id = ?1",
            params![id, title, side],
        )
        .map_err(|e| unique(e, &format!("There is already a section called {title}.")))?;
    found(n, "That section")
}

fn check_section_title(title: &str) -> Result<&str> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Error::Rule(
            "Name the section, for example Experience.".into(),
        ));
    }
    Ok(title)
}

pub fn remove_section(conn: &Connection, id: i64) -> Result<()> {
    let n: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM cv_entries WHERE section_id = ?1)
              + (SELECT count(*) FROM cv_skills WHERE section_id = ?1)",
        [id],
        |r| r.get(0),
    )?;
    if n > 0 {
        return Err(Error::Rule(format!(
            "This section still holds {}. Move or remove {} first.",
            if n == 1 {
                "1 item".to_owned()
            } else {
                format!("{n} items")
            },
            if n == 1 { "it" } else { "them" }
        )));
    }
    found(
        conn.execute("DELETE FROM cv_sections WHERE id = ?1", [id])?,
        "That section",
    )
}

fn section_row(r: &Row) -> rusqlite::Result<Section> {
    Ok(Section {
        id: r.get(0)?,
        title: r.get(1)?,
        kind: r.get(2)?,
        side: r.get(3)?,
    })
}

/// In print order.
pub fn sections(conn: &Connection) -> Result<Vec<Section>> {
    let mut st = conn.prepare("SELECT id, title, kind, side FROM cv_sections ORDER BY sort, id")?;
    Ok(st
        .query_map([], section_row)?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn section(conn: &Connection, id: i64) -> Result<Section> {
    conn.query_row(
        "SELECT id, title, kind, side FROM cv_sections WHERE id = ?1",
        [id],
        section_row,
    )
    .optional()?
    .ok_or_else(|| Error::Rule("That section no longer exists.".into()))
}

pub fn reorder_sections(conn: &Connection, ids: &[i64]) -> Result<()> {
    reorder(conn, "cv_sections", ids)
}

// ---- skills and languages

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skill {
    pub id: i64,
    pub section_id: i64,
    pub name: String,
    /// Out of ten; `None` for a language, which prints its note instead.
    pub rating: Option<u8>,
    /// "Mother tongue, IELTS 8.5".
    pub note: Option<String>,
}

pub fn add_skill(
    conn: &Connection,
    section_id: i64,
    name: &str,
    rating: Option<u8>,
    note: Option<&str>,
) -> Result<i64> {
    let name = check_skill(conn, section_id, name, rating)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_skills (id, section_id, name, rating, note, sort)
         VALUES (?5, ?1, ?2, ?3, ?4, (SELECT coalesce(max(sort), 0) + 1 FROM cv_skills))",
        params![section_id, name, rating, opt(note), new_id],
    )?;
    let id = new_id;
    crate::search::index(conn, "cv_skill", id, name)?;
    Ok(id)
}

pub fn update_skill(
    conn: &Connection,
    id: i64,
    name: &str,
    rating: Option<u8>,
    note: Option<&str>,
) -> Result<()> {
    let section_id: i64 = conn
        .query_row(
            "SELECT section_id FROM cv_skills WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(|| Error::Rule("That skill no longer exists.".into()))?;
    let name = check_skill(conn, section_id, name, rating)?;
    conn.execute(
        "UPDATE cv_skills SET name = ?2, rating = ?3, note = ?4 WHERE id = ?1",
        params![id, name, rating, opt(note)],
    )?;
    crate::search::index(conn, "cv_skill", id, name)
}

fn check_skill<'a>(
    conn: &Connection,
    section_id: i64,
    name: &'a str,
    rating: Option<u8>,
) -> Result<&'a str> {
    if section(conn, section_id)?.kind != "skills" {
        return Err(Error::Rule(
            "Skills go in a skills section. Choose one, or add a section of skills.".into(),
        ));
    }
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Rule("Enter the skill or language.".into()));
    }
    if rating.is_some_and(|r| r > 10) {
        return Err(Error::Rule("A rating is out of ten: 0 to 10.".into()));
    }
    Ok(name)
}

pub fn remove_skill(conn: &Connection, id: i64) -> Result<()> {
    found(
        conn.execute("DELETE FROM cv_skills WHERE id = ?1", [id])?,
        "That skill",
    )?;
    conn.execute(
        "DELETE FROM search_index WHERE area = 'cv_skill' AND row_id = ?1",
        [id],
    )?;
    Ok(())
}

pub fn skills(conn: &Connection, section_id: i64) -> Result<Vec<Skill>> {
    let mut st = conn.prepare(
        "SELECT id, section_id, name, rating, note FROM cv_skills WHERE section_id = ?1 ORDER BY sort, id",
    )?;
    Ok(st
        .query_map([section_id], |r| {
            Ok(Skill {
                id: r.get(0)?,
                section_id: r.get(1)?,
                name: r.get(2)?,
                rating: r.get(3)?,
                note: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn reorder_skills(conn: &Connection, ids: &[i64]) -> Result<()> {
    reorder(conn, "cv_skills", ids)
}

// ---- shared

/// Sets `sort` to each id's position in `ids`. `table` is one of this module's own names.
fn reorder(conn: &Connection, table: &str, ids: &[i64]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            &format!("UPDATE {table} SET sort = ?2 WHERE id = ?1"),
            params![id, i64::try_from(i).unwrap_or(i64::MAX)],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// An UPDATE or DELETE that touched no row means the thing was removed meanwhile.
fn found(rows: usize, what: &str) -> Result<()> {
    if rows == 0 {
        return Err(Error::Rule(format!("{what} no longer exists.")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
