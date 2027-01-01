//! Export to Spectrum: a data file beside a style. The first export into a folder copies the style;
//! every export rewrites the data file. What you change in Spectrum is never overwritten: a cover
//! letter's body file is created once, and the photo is replaced only while it is still the copy
//! Bagel wrote (the data file carries that copy's SHA-256).

use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rusqlite::Connection;
use sha2::{Digest as _, Sha256};

use super::{
    Contact, Entry, EntryLink, Printing, Profile, Section, Skill, applications, contacts, entries,
    photo, photo_extension, printed_photo, profile, roles, sections, skills,
};
use crate::{Error, Result};
use style::copy_style;

mod folder;
mod render;
mod style;

pub use folder::{folder_beside, new_folder, suggest_folder};
pub use render::missing_letters;

pub const DATA_LATEX: &str = "cv-data.tex";
pub const DATA_TYPST: &str = "cv.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Latex,
    Typst,
}

impl Format {
    pub fn data_file(self) -> &'static str {
        match self {
            Self::Latex => DATA_LATEX,
            Self::Typst => DATA_TYPST,
        }
    }

    fn body_file(self) -> &'static str {
        match self {
            Self::Latex => "letter-body.tex",
            Self::Typst => "letter-body.typ",
        }
    }

    /// The file of Bagel's own style that the others read.
    fn style_file(self) -> &'static str {
        match self {
            Self::Latex => "style.tex",
            Self::Typst => "style.typ",
        }
    }
}

/// What an export adds to its style, and what Spectrum builds from it. A style folder may be an
/// earlier export, or hold a sample: another company's letter or another person's photo must not
/// come along with the style. At the folder's top level only.
const NOT_STYLE: [&str; 9] = [
    DATA_LATEX,
    DATA_TYPST,
    "letter-body.tex",
    "letter-body.typ",
    "photo.jpg",
    "photo.png",
    "cv.pdf",
    "letter.pdf",
    "letter-cv.pdf",
];

/// The photo's two names.
const PHOTOS: [&str; 2] = ["photo.jpg", "photo.png"];

/// Bagel's plain one-column style, one per format: `cv`, `letter` and `letter-cv` main files
/// that share `style`.
const BUILT_IN_LATEX: [(&str, &str); 4] = [
    ("style.tex", include_str!("styles/latex/style.tex")),
    ("cv.tex", include_str!("styles/latex/cv.tex")),
    ("letter.tex", include_str!("styles/latex/letter.tex")),
    ("letter-cv.tex", include_str!("styles/latex/letter-cv.tex")),
];
const BUILT_IN_TYPST: [(&str, &str); 4] = [
    ("style.typ", include_str!("styles/typst/style.typ")),
    ("cv.typ", include_str!("styles/typst/cv.typ")),
    ("letter.typ", include_str!("styles/typst/letter.typ")),
    ("letter-cv.typ", include_str!("styles/typst/letter-cv.typ")),
];

/// One section as it prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocSection {
    pub section: Section,
    /// Each record with its earlier roles.
    pub records: Vec<(Entry, Vec<Entry>)>,
    pub skills: Vec<Skill>,
}

/// The cover letter's parts; the body is the file you write in Spectrum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LetterParts {
    pub recipient: Vec<String>,
    /// "9 December 2026"
    pub date: String,
    pub subject: String,
}

/// The id of the section made from an application's letters, which no stored one has.
const REFEREES: i64 = 0;

/// The people whose letters an application uses, as a last section of the main column. An
/// ordinary section: every style prints it, also one copied before referees could be printed.
fn referees(conn: &Connection, application: i64, chinese: bool) -> Result<Option<DocSection>> {
    let mut records: Vec<(Entry, Vec<Entry>)> = Vec::new();
    for letter in applications::application_letters(conn, application)? {
        let p = super::person(conn, letter.referee_id)?;
        if records.iter().any(|(e, _)| e.id == p.id) {
            continue;
        }
        let place = [p.role, p.organisation].into_iter().flatten();
        let place = place.collect::<Vec<_>>().join(", ");
        let e = Entry {
            id: p.id,
            section_id: REFEREES,
            parent_id: None,
            title: p.name,
            place: Some(place).filter(|p| !p.is_empty()),
            starts: None,
            ends: None,
            bullets: Vec::new(),
            links: (p.email.into_iter())
                .map(|email| EntryLink {
                    url: format!("mailto:{email}"),
                    label: email,
                })
                .collect(),
            assessment_id: None,
        };
        records.push((e, Vec::new()));
    }
    Ok((!records.is_empty()).then(|| DocSection {
        section: Section {
            id: REFEREES,
            title: if chinese { "推薦人" } else { "Referees" }.into(),
            kind: "entries".into(),
            side: false,
        },
        records,
        skills: Vec::new(),
    }))
}

/// What an export writes, read from the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    pub profile: Profile,
    pub contacts: Vec<Contact>,
    /// Non-empty sections, in print order.
    pub sections: Vec<DocSection>,
    pub letter: Option<LetterParts>,
    /// `photo.jpg` or `photo.png` when there is a photo.
    pub photo: Option<String>,
    /// Dates and the letter's own words in Chinese.
    pub chinese: bool,
}

impl Document {
    /// For the line above the button, "3 records · 6 skills · 3 languages": records, rated
    /// skills, and skills with no rating (languages).
    pub fn counts(&self) -> (usize, usize, usize) {
        let own = self.sections.iter().filter(|s| s.section.id != REFEREES);
        let records = own.map(|s| s.records.len()).sum();
        let (rated, languages) = self
            .sections
            .iter()
            .flat_map(|s| &s.skills)
            .partition::<Vec<_>, _>(|s| s.rating.is_some());
        (records, rated.len(), languages.len())
    }
}

/// The CV as it will print. With an application, only its ticked records are included (your
/// profile, skills and languages always are) and the cover letter's parts are filled in.
pub fn document(
    conn: &Connection,
    application: Option<i64>,
    today: NaiveDate,
    print: Printing,
) -> Result<Document> {
    let profile = profile(conn)?.ok_or_else(|| {
        Error::Rule("Fill in your name under Profile and contact lines before exporting.".into())
    })?;
    let (ticked, letter) = match application {
        Some(id) => {
            let a = applications::application(conn, id)?;
            let letter = LetterParts {
                recipient: a
                    .recipient
                    .iter()
                    .flat_map(|r| r.lines())
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_owned)
                    .collect(),
                date: today
                    .format(if print.chinese {
                        "%Y年%-m月%-d日"
                    } else {
                        "%-d %B %Y"
                    })
                    .to_string(),
                subject: a.subject_line(print.chinese),
            };
            (
                Some(applications::application_entries(conn, id)?),
                Some(letter),
            )
        }
        None => (None, None),
    };
    let mut out = Vec::new();
    for section in sections(conn)? {
        let mut records = Vec::new();
        for e in entries(conn, section.id)? {
            if ticked.as_ref().is_none_or(|t| t.contains(&e.id)) {
                let earlier = roles(conn, e.id)?;
                records.push((e, earlier));
            }
        }
        let skills = skills(conn, section.id)?;
        if !records.is_empty() || !skills.is_empty() {
            out.push(DocSection {
                section,
                records,
                skills,
            });
        }
    }
    if let Some(id) = application.filter(|_| print.referees) {
        out.extend(referees(conn, id, print.chinese)?);
    }
    let photo = photo(conn)?.as_deref().and_then(photo_name);
    Ok(Document {
        profile,
        contacts: contacts(conn)?,
        sections: out,
        letter,
        photo,
        chinese: print.chinese,
    })
}

/// One export.
#[derive(Clone, Debug)]
pub struct Export<'a> {
    pub folder: &'a Path,
    pub format: Format,
    /// A folder of the user's own whose files read the data file; `None` is Bagel's plain style.
    /// Spectrum's own templates don't read it: they hold a sample CV.
    pub style: Option<&'a Path>,
    /// Set for an application's CV or cover letter; the folder is then linked to it.
    pub application: Option<i64>,
    /// The cover letter's date.
    pub today: NaiveDate,
    pub print: Printing,
}

/// Writes the export and returns the data file's path. The style is copied only on the first
/// export into the folder (no data file there yet), and never over a file already there. When it
/// fails, a folder it made goes again, so that the next try gets the same name.
pub fn export(conn: &Connection, e: &Export) -> Result<PathBuf> {
    let doc = document(conn, e.application, e.today, e.print)?;
    folder::refuse_taken(conn, e.application, e.folder)?;
    if let Some(parent) = e.folder.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let made = std::fs::create_dir(e.folder).is_ok();
    if !made {
        std::fs::create_dir_all(e.folder)?; // it is there already, or this says why it can't be
    }
    let written = write(conn, e, &doc);
    if made && written.is_err() {
        let _ = std::fs::remove_dir_all(e.folder);
    }
    written
}

/// Whether Bagel exported into `folder` before: a data file by that name may be the user's own.
pub fn exported(folder: &Path, format: Format) -> bool {
    std::fs::read_to_string(folder.join(format.data_file())).is_ok_and(|text| match format {
        Format::Latex => text.starts_with("% cv-data.tex: written by Bagel"),
        Format::Typst => serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| {
            ["name_alt", "main", "side", "letter"]
                .iter()
                .all(|k| v.get(k).is_some())
        }),
    })
}

fn write(conn: &Connection, e: &Export, doc: &Document) -> Result<PathBuf> {
    let data = e.folder.join(e.format.data_file());
    if data.exists() && !exported(e.folder, e.format) {
        return Err(Error::Rule(format!(
            "The {} in this folder isn't one Bagel wrote, and the export would replace it. Choose another folder.",
            e.format.data_file()
        )));
    }
    if !data.exists() {
        if let Some(style) = e.style {
            copy_style(style, e)?;
        } else {
            write_built_in(e, |name| !name.starts_with("letter"))?;
        }
    }
    // The letters need its text, which only an application has. A folder of the full CV may get
    // its first application later.
    let style = e.folder.join(e.format.style_file());
    if e.application.is_some()
        && e.style.is_none()
        && style.exists()
        && !e.folder.join(e.format.body_file()).exists()
    {
        write_built_in(e, |name| name.starts_with("letter"))?;
    }
    remove_old_photo(e, doc.photo.as_deref());
    let mut photo_sha = None;
    if let (Some(name), Some(bytes)) = (&doc.photo, printed_photo(conn)?) {
        write_photo(e.folder, name, &bytes)?;
        photo_sha = Some(sha(&bytes));
    }
    if e.application.is_some() {
        let body = match e.format {
            Format::Latex => render::body("%", e.print.chinese),
            Format::Typst => render::body("//", e.print.chinese),
        };
        write_new(&e.folder.join(e.format.body_file()), body.as_bytes())?;
    }
    let text = match e.format {
        Format::Latex => render::latex(doc, photo_sha.as_deref()),
        Format::Typst => render::json(doc, photo_sha.as_deref()),
    };
    std::fs::write(&data, text)?;
    if let Some(id) = e.application {
        applications::set_application_folder(conn, id, e.folder)?;
    }
    Ok(data)
}

fn sha(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn photo_name(bytes: &[u8]) -> Option<String> {
    photo_extension(bytes).map(|ext| format!("photo.{ext}"))
}

/// Whether an exported folder has another photo than the profile: `export` keeps one it can't tell
/// is its own.
pub fn own_photo(conn: &Connection, folder: &Path) -> Result<Option<String>> {
    let Some(bytes) = printed_photo(conn)? else {
        return Ok(None);
    };
    let name = photo_name(&bytes);
    let there = name.as_ref().map(|n| std::fs::read(folder.join(n)));
    Ok(name.filter(|_| matches!(there, Some(Ok(t)) if t != bytes)))
}

/// Whether the data file `data` names this file's hash: Bagel wrote it.
fn names(folder: &Path, data: &str, sha: &str) -> bool {
    std::fs::read_to_string(folder.join(data)).is_ok_and(|text| text.contains(sha))
}

/// Takes away the copy of a photo that the profile no longer has, or has in the other format. One
/// that Bagel didn't write stays, and so does one the other format's data file still prints.
fn remove_old_photo(e: &Export, now: Option<&str>) {
    let other = match e.format {
        Format::Latex => DATA_TYPST,
        Format::Typst => DATA_LATEX,
    };
    for name in PHOTOS.iter().filter(|n| Some(**n) != now) {
        let path = e.folder.join(name);
        if let Ok(there) = std::fs::read(&path).map(|b| sha(&b))
            && names(e.folder, e.format.data_file(), &there)
            && !names(e.folder, other, &there)
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Writes the photo when it is missing, or when the file there is byte for byte the copy Bagel
/// last wrote (either data file names its hash). Anything else is yours, and stays.
fn write_photo(folder: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = folder.join(name);
    if path.exists() {
        let there = sha(&std::fs::read(&path)?);
        let ours = [DATA_LATEX, DATA_TYPST]
            .iter()
            .any(|data| names(folder, data, &there));
        if !ours || there == sha(bytes) {
            return Ok(());
        }
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Writes `bytes` unless `path` already exists.
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    if !path.exists() {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Writes the files of Bagel's own style whose names `wanted` picks, and none that is there.
fn write_built_in(e: &Export, wanted: fn(&str) -> bool) -> Result<()> {
    let files = match e.format {
        Format::Latex => &BUILT_IN_LATEX,
        Format::Typst => &BUILT_IN_TYPST,
    };
    for (name, text) in files.iter().filter(|(name, _)| wanted(name)) {
        write_new(&e.folder.join(name), text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_folder;
#[cfg(test)]
mod tests_print;
#[cfg(test)]
mod tests_style;
