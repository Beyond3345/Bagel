//! Import an existing CV from .txt, .md or .docx: headings become sections, other lines become
//! records with the dates at their end, and bullets become a record's lines. Under a skills or
//! languages heading each line is a skill. The result is shown before it is added.

use std::path::Path;

use rusqlite::Connection;

use super::months::month_year;
use super::{
    Entry, EntryInput, Section, Skill, add_entry, add_section, add_skill, entries, roles, sections,
    skills,
};
use crate::{Error, Result};

use headings::{Heading, Headings, is_skills};
use records::Item;

mod docx;
mod headings;
mod lines;
mod records;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedRecord {
    pub title: String,
    /// `YYYY-MM`, when the line ended in clear dates.
    pub starts: Option<String>,
    /// `YYYY-MM` or `present`.
    pub ends: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    /// The section's title, from a heading.
    pub title: String,
    pub records: Vec<ImportedRecord>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub sections: usize,
    /// Records and skills added.
    pub records: usize,
    /// Left out: the CV has the same one already.
    pub skipped: usize,
}

/// Reads a CV file by its extension.
pub fn parse_file(path: &Path) -> Result<Vec<Imported>> {
    let ext = path
        .extension()
        .map_or_default(|e| e.to_string_lossy().to_lowercase());
    if !["txt", "md", "markdown", "docx"].contains(&ext.as_str()) {
        return Err(Error::Rule(
            "Bagel imports .txt, .md and .docx files. Save the CV as one of those first.".into(),
        ));
    }
    let bytes = std::fs::read(path).map_err(|_| {
        Error::Rule(format!(
            "{} could not be read. Check it still exists and choose it again.",
            path.display()
        ))
    })?;
    let text = if ext == "docx" {
        docx::read(&bytes).ok_or_else(|| {
            Error::Rule(
                "This .docx could not be opened. Open it in Word, save it again as .docx, and \
                 import that copy."
                    .into(),
            )
        })?
    } else {
        decode(&bytes).ok_or_else(|| {
            Error::Rule(
                "This file is not in UTF-8, so its text can't be read safely. Save it again with \
                 the encoding UTF-8 and import that copy."
                    .into(),
            )
        })?
    };
    Ok(parse_text(&text))
}

/// UTF-8, or UTF-16 with its mark, as Windows Notepad writes them.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |of: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().map(|b| of(*b)).collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// A heading and the lines under it.
struct Block {
    title: String,
    items: Vec<Item>,
}

/// The sections and records of a CV's text (Markdown, or plain).
pub fn parse_text(text: &str) -> Vec<Imported> {
    let lines = lines::read(text);
    let headings = Headings::of(&lines);
    // lines before any heading go under "Imported"
    let mut blocks = vec![Block {
        title: "Imported".into(),
        items: Vec::new(),
    }];
    for (i, line) in lines.iter().enumerate() {
        if lines::rule(&line.text) {
            continue; // an underline or a horizontal rule
        }
        let now = blocks.len() - 1;
        let heading = headings.at(&lines, i, is_skills(&blocks[now].title));
        if matches!(heading, Some(Heading::Section)) {
            blocks.push(Block {
                title: headings::title(&line.text).to_owned(),
                items: Vec::new(),
            });
        } else {
            blocks[now].items.push(Item {
                line: line.clone(),
                starts: heading.is_some(),
            });
        }
    }
    let mut out: Vec<Imported> = Vec::new();
    for Block { title, items } in blocks {
        let records = if is_skills(&title) {
            records::skills(items)
        } else {
            records::read(items)
        };
        if !records.is_empty() {
            out.push(Imported { title, records });
        } else if !headings::known(&title) && title != "Imported" {
            // Nothing under it, so it was no heading (a name at the top): it is kept as a record of
            // the section before it.
            if out.is_empty() {
                out.push(Imported {
                    title: "Imported".into(),
                    records: Vec::new(),
                });
            }
            if let Some(last) = out.last_mut() {
                last.records.push(records::from_heading(&title));
            }
        }
    }
    out
}

/// The section a heading's records go to: one of the same name (case ignored).
fn target(existing: &[Section], title: &str) -> Option<Section> {
    existing
        .iter()
        .find(|e| e.title.to_lowercase() == title.trim().to_lowercase())
        .cloned()
}

/// A line under a skills heading as a name and a note: `English: IELTS 8` or lines under the name.
/// A skill has no dates of its own, so they go in the note too.
fn skill(r: &ImportedRecord) -> (String, Option<String>) {
    let (name, note) = match r.title.split_once([':', '：']) {
        Some((n, rest)) if !n.trim().is_empty() => (n.trim(), rest.trim()),
        _ => (r.title.trim(), ""),
    };
    let month = |s: &String| month_year(s).map_or("Present".into(), |(m, y)| format!("{m} {y}"));
    let dates: Vec<String> = r.starts.iter().chain(&r.ends).map(month).collect();
    let dates = dates.join(" – ");
    let notes: Vec<&str> = std::iter::once(note)
        .chain(r.lines.iter().map(|l| l.trim()))
        .chain([dates.as_str()])
        .filter(|n| !n.is_empty())
        .collect();
    (
        name.to_owned(),
        (!notes.is_empty()).then(|| notes.join(", ")),
    )
}

/// What the CV has of a record in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    No,
    /// The same record: it is not added again.
    Same,
    /// One of the same title and start with other lines, another end or another note.
    Changed,
}

/// For each record of a section in `parsed`, what `same` and `alike` find among the CV's own
/// `have`. Each of those answers for one record: two jobs may have the same title and no dates.
fn compare<T>(
    records: &[ImportedRecord],
    have: &[T],
    same: impl Fn(&ImportedRecord, &T) -> bool,
    alike: impl Fn(&ImportedRecord, &T) -> bool,
) -> Vec<There> {
    let same_as: Vec<Option<usize>> = records
        .iter()
        .map(|r| have.iter().position(|h| same(r, h)))
        .collect();
    let mut taken: Vec<usize> = same_as.iter().copied().flatten().collect();
    records
        .iter()
        .zip(&same_as)
        .map(|(r, same)| {
            if same.is_some() {
                return There::Same;
            }
            let like = (0..have.len()).find(|i| !taken.contains(i) && alike(r, &have[*i]));
            taken.extend(like);
            if like.is_some() {
                There::Changed
            } else {
                There::No
            }
        })
        .collect()
}

/// What the CV has already, for each section and record in `parsed`. A record is known again by
/// its title and start, also when its place was moved out of the title into its own field.
pub fn already_there(conn: &Connection, parsed: &[Imported]) -> Result<Vec<Vec<There>>> {
    let existing = sections(conn)?;
    parsed
        .iter()
        .map(|s| {
            let Some(to) = target(&existing, &s.title) else {
                return Ok(vec![There::No; s.records.len()]);
            };
            if to.kind == "skills" {
                let have = skills(conn, to.id)?;
                let same =
                    |r: &ImportedRecord, k: &Skill| skill(r) == (k.name.clone(), k.note.clone());
                let alike = |r: &ImportedRecord, k: &Skill| skill(r).0 == k.name;
                return Ok(compare(&s.records, &have, same, alike));
            }
            let mut have = entries(conn, to.id)?;
            for e in have.clone() {
                have.extend(roles(conn, e.id)?);
            }
            let alike = |r: &ImportedRecord, e: &Entry| {
                let placed = e.place.as_ref().map(|p| format!("{}, {p}", e.title));
                let title = r.title.trim();
                (e.title == title || placed.as_deref() == Some(title)) && e.starts == r.starts
            };
            let same = |r: &ImportedRecord, e: &Entry| {
                alike(r, e) && e.ends == r.ends && e.bullets == r.lines
            };
            Ok(compare(&s.records, &have, same, alike))
        })
        .collect()
}

/// Adds what was parsed, except what the CV has already. A section of the same name (case ignored)
/// is reused; others are added to the main column, as skills under a skills heading.
pub fn add_imported(conn: &Connection, parsed: &[Imported]) -> Result<ImportReport> {
    let tx = conn.unchecked_transaction()?;
    let there = already_there(&tx, parsed)?;
    let mut report = ImportReport::default();
    for (s, there) in parsed.iter().zip(there) {
        let new: Vec<_> = s
            .records
            .iter()
            .zip(&there)
            .filter_map(|(r, there)| (*there != There::Same).then_some(r))
            .collect();
        report.skipped += s.records.len() - new.len();
        report.records += new.len();
        if new.is_empty() {
            continue;
        }
        let (id, kind) = if let Some(e) = target(&sections(&tx)?, &s.title) {
            (e.id, e.kind)
        } else {
            report.sections += 1;
            let kind = if is_skills(&s.title) {
                "skills"
            } else {
                "entries"
            };
            (add_section(&tx, &s.title, kind, false)?, kind.to_owned())
        };
        if kind == "skills" {
            for r in new {
                let (name, note) = skill(r);
                add_skill(&tx, id, &name, None, note.as_deref())?;
            }
            continue;
        }
        // Records without dates, or of one month, are shown newest first: added from the last to
        // the first, they keep the file's order.
        for r in new.into_iter().rev() {
            add_entry(
                &tx,
                id,
                &EntryInput {
                    title: r.title.clone(),
                    starts: r.starts.clone(),
                    ends: r.ends.clone(),
                    bullets: r.lines.clone(),
                    ..EntryInput::default()
                },
            )?;
        }
    }
    tx.commit()?;
    Ok(report)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_layouts;
