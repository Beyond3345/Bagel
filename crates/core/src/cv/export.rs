//! Export to Spectrum: a data file beside a style. The first export into a folder copies the style;
//! every export rewrites the data file. What you change in Spectrum is never overwritten: a cover
//! letter's body file is created once, and the photo is replaced only while it is still the copy
//! Bagel wrote (the data file carries that copy's SHA-256).

use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use rusqlite::Connection;
use sha2::{Digest as _, Sha256};

use super::{
    Contact, Entry, Profile, Section, Skill, applications, contacts, entries, photo,
    photo_extension, profile, roles, sections, skills,
};
use crate::{Error, Result};

mod folder;
mod render;

pub use folder::suggest_folder;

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
}

/// What an export adds to its style, and what Spectrum builds from it. A style folder may be an
/// earlier export, or hold a sample: another company's letter or another person's photo must not
/// come along with the style.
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
}

impl Document {
    /// For the line above the button, "3 records · 6 skills · 3 languages": records, rated
    /// skills, and skills with no rating (languages).
    pub fn counts(&self) -> (usize, usize, usize) {
        let records = self.sections.iter().map(|s| s.records.len()).sum();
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
pub fn document(conn: &Connection, application: Option<i64>, today: NaiveDate) -> Result<Document> {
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
                date: today.format("%-d %B %Y").to_string(),
                subject: a.subject_line(),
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
    let photo = photo(conn)?.as_deref().and_then(photo_name);
    Ok(Document {
        profile,
        contacts: contacts(conn)?,
        sections: out,
        letter,
        photo,
    })
}

/// One export.
#[derive(Clone, Debug)]
pub struct Export<'a> {
    pub folder: &'a Path,
    pub format: Format,
    /// A Spectrum template folder in the "cv" category; `None` is Bagel's plain style.
    pub style: Option<&'a Path>,
    /// Set for an application's CV or cover letter; the folder is then linked to it.
    pub application: Option<i64>,
    /// The cover letter's date.
    pub today: NaiveDate,
}

/// Writes the export and returns the data file's path. The style is copied only on the first
/// export into the folder (no data file there yet), and never over a file already there. When it
/// fails, a folder it made goes again, so that the next try gets the same name.
pub fn export(conn: &Connection, e: &Export) -> Result<PathBuf> {
    let doc = document(conn, e.application, e.today)?;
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

fn write(conn: &Connection, e: &Export, doc: &Document) -> Result<PathBuf> {
    let data = e.folder.join(e.format.data_file());
    if !data.exists() {
        if let Some(style) = e.style {
            copy_new(style, e.folder, &e.folder.canonicalize()?, &NOT_STYLE)?;
        } else {
            let files = match e.format {
                Format::Latex => &BUILT_IN_LATEX,
                Format::Typst => &BUILT_IN_TYPST,
            };
            for (name, text) in files {
                write_new(&e.folder.join(name), text.as_bytes())?;
            }
        }
    }
    let mut photo_sha = None;
    if let (Some(name), Some(bytes)) = (&doc.photo, photo(conn)?) {
        write_photo(e.folder, name, &bytes)?;
        photo_sha = Some(sha(&bytes));
    }
    if e.application.is_some() {
        let body = match e.format {
            Format::Latex => render::LATEX_BODY,
            Format::Typst => render::TYPST_BODY,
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
    let Some(bytes) = photo(conn)? else {
        return Ok(None);
    };
    let name = photo_name(&bytes);
    let there = name.as_ref().map(|n| std::fs::read(folder.join(n)));
    Ok(name.filter(|_| matches!(there, Some(Ok(t)) if t != bytes)))
}

/// Writes the photo when it is missing, or when the file there is byte for byte the copy Bagel
/// last wrote (either data file names its hash). Anything else is yours, and stays.
fn write_photo(folder: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let path = folder.join(name);
    if path.exists() {
        let there = sha(&std::fs::read(&path)?);
        let ours = [DATA_LATEX, DATA_TYPST]
            .iter()
            .filter_map(|f| std::fs::read_to_string(folder.join(f)).ok())
            .any(|data| data.contains(&there));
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

/// Copies a style folder into `to`, keeping every file already there. `out` is the export's own
/// folder: it may be inside the style's, and so may earlier exports; neither is part of the style.
/// Nor are the names in `skip`, at the top level.
fn copy_new(from: &Path, to: &Path, out: &Path, skip: &[&str]) -> Result<()> {
    let list = std::fs::read_dir(from).map_err(|_| {
        Error::Rule(format!(
            "The style folder {} was not found. Choose the style again.",
            from.display()
        ))
    })?;
    // read whole first: the copies may land in the folder being listed
    for item in list.collect::<std::io::Result<Vec<_>>>()? {
        let target = to.join(item.file_name());
        let path = item.path();
        if item.file_type()?.is_dir() {
            if path.canonicalize()? == out
                || path.join(DATA_LATEX).exists()
                || path.join(DATA_TYPST).exists()
            {
                continue;
            }
            std::fs::create_dir_all(&target)?;
            copy_new(&path, &target, out, &[])?;
        } else if !target.exists()
            && !skip
                .iter()
                .any(|s| item.file_name().eq_ignore_ascii_case(s))
        {
            std::fs::copy(path, &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_folder;
