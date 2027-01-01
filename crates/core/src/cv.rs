//! The CV: your profile and contact lines, sections in a main or side column, records with stacked
//! earlier roles, rated skills and languages. Bagel records it; Spectrum typesets it from a style
//! (`export`). Applications are in `applications`; referees and letters in `people`.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::courses::unique;
use crate::library::opt;
use crate::links::{has_scheme, with_scheme};
use crate::{Error, Result};

mod app_file;
mod applications;
mod edit;
mod entries;
mod export;
mod files;
mod import;
mod matching;
mod months;
mod people;
mod photo;
mod skills;

pub use app_file::{
    APPLICATIONS_FILE, ApplicationSeen, ApplicationsFile, PlannedApplication, add_applications,
    parse_applications, preview_applications, read_applications,
};
pub use applications::{
    APPLICATION_KINDS, APPLICATION_STATUSES, Application, ApplicationInput, Printing,
    add_application, application, application_entries, application_folder, application_letters,
    applications, duplicate_application, include_entries, include_entry, include_letter,
    remove_application, save_application, set_application_folder, set_application_status,
    set_left_out, set_printing, upcoming_deadlines, used_in,
};
pub use edit::{
    edit_application, edit_contact, edit_entry, edit_letter, edit_person, edit_profile,
    edit_section, edit_skill,
};
pub use entries::{
    Entry, EntryInput, EntryLink, add_entry, add_role, alike, counts, entries, entry, move_entry,
    remove_entry, roles, save_assessment, shift_entry,
};
pub use export::{
    DATA_LATEX, DATA_TYPST, DocSection, Document, Export, Format, LetterParts, document, export,
    exported, folder_beside, missing_letters, new_folder, own_photo, suggest_folder,
};
pub use files::{
    Attachment, FileOwner, MAX_FILE, attach_file, attach_files, attachments, clear_copies,
    remove_attachment, save_attachment, save_attachments, write_attachment,
};
pub(crate) use import::unmarked;
pub use import::{
    Added, AddedTop, ImportReport, Imported, ImportedRecord, There, Top, add_imported, add_top,
    already_there, doubtful, news as top_news, parse_file, parse_text, remove_imported, remove_top,
    take_top,
};
pub use matching::{Match, Scored, Tier, advert_keywords, match_records};
pub(crate) use people::reindex_letters;
pub use people::{
    LETTER_STATUSES, Letter, LetterInput, Person, PersonInput, add_letter, add_person, letter,
    letters, people, person, remove_letter, remove_person,
};
// A whole row at once. Screens save with `edit_*`, which can't undo what a sync brought.
pub(crate) use applications::update_application;
pub(crate) use entries::update_entry;
pub(crate) use people::{update_letter, update_person};
pub use photo::{photo, set_photo};
pub(crate) use photo::{photo_extension, printed_photo};
pub(crate) use skills::update_skill;
pub use skills::{Skill, add_skill, remove_skill, reorder_skills, skills};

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
pub(crate) fn set_profile(conn: &Connection, p: &Profile) -> Result<()> {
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
        let to = self.url.as_deref().unwrap_or(&self.label).trim();
        // "Where it points" may hold a plain address or number, or a web page ("wa.me/852...")
        let plain = |web: fn(&str) -> bool| self.url.is_none() || !(has_scheme(to) || web(to));
        match self.kind.as_str() {
            "email" if plain(|t| !t.contains('@') || t.contains('/')) => format!("mailto:{to}"),
            "phone" if plain(|t| t.chars().any(char::is_alphabetic)) => dial(to),
            _ => with_scheme(to).unwrap_or_default(),
        }
    }
}

/// A `tel:` link to the first number in `text`: "+44 (0)20 7946 0000 ext. 56" is
/// `tel:+442079460000;ext=56`.
fn dial(text: &str) -> String {
    let text = text.trim();
    // the zero is for calls inside the country, and the code before it is for calls from outside
    let text = if text.starts_with('+') {
        text.replace("(0)", "")
    } else {
        text.to_owned()
    };
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let from = text.find(|c: char| c == '+' || c.is_ascii_digit());
    let number = &text[from.unwrap_or(text.len())..];
    let end = number.find(|c: char| c.is_alphabetic() || matches!(c, '/' | ',' | ';' | '#'));
    let (number, rest) = number.split_at(end.unwrap_or(number.len()));
    let plus = if number.starts_with('+') { "+" } else { "" };
    let low = rest.trim_start_matches([',', ';', ' ']).to_lowercase();
    let extension = ["extension", "ext", "x", "#"]
        .iter()
        .find_map(|w| low.strip_prefix(w))
        .map(digits)
        .filter(|e| !e.is_empty())
        .map_or_else(String::new, |e| format!(";ext={e}"));
    format!("tel:{plus}{}{extension}", digits(number))
}

fn check_contact(kind: &str, label: &str, url: Option<&str>) -> Result<()> {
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
    let address = |l: &str| l.contains('.') && !l.contains(char::is_whitespace);
    if kind == "link" && opt(url).is_none() && !address(label.trim()) {
        return Err(Error::Rule(
            "Enter where the link points, for example https://example.com.".into(),
        ));
    }
    Ok(())
}

pub fn add_contact(conn: &Connection, kind: &str, label: &str, url: Option<&str>) -> Result<i64> {
    check_contact(kind, label, url)?;
    let new_id = crate::db::new_id();
    conn.execute(
        "INSERT INTO cv_contacts (id, kind, label, url, sort)
         VALUES (?4, ?1, ?2, ?3, (SELECT coalesce(max(sort), 0) + 1 FROM cv_contacts))",
        params![kind, label.trim(), opt(url), new_id],
    )?;
    Ok(new_id)
}

pub(crate) fn update_contact(
    conn: &Connection,
    id: i64,
    kind: &str,
    label: &str,
    url: Option<&str>,
) -> Result<()> {
    check_contact(kind, label, url)?;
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
pub(crate) fn update_section(conn: &Connection, id: i64, title: &str, side: bool) -> Result<()> {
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
