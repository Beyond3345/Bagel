//! Import an existing CV from .txt, .md or .docx: headings become sections, other lines become
//! records with the dates at their end, and bullets become a record's lines. Under a skills or
//! languages heading each line is a skill. The result is shown before it is added.

use std::path::Path;

use rusqlite::Connection;

use super::months::{month_year, trailing};
use super::{
    Entry, EntryInput, Section, add_entry, add_section, add_skill, entries, roles, sections, skills,
};
use crate::{Error, Result};

mod docx;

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

enum Heading {
    /// `#` or underlined: a heading for certain.
    Marked(String),
    /// A line in capitals: a heading only if something follows it.
    Capitals(String),
}

/// A Markdown heading (`#`), a heading underlined with `===` or `---`, or a line in capitals. A
/// capital line with a number in it is a fact ("GPA 3.85/4.30"), not a heading.
fn heading(line: &str, next: Option<&str>) -> Option<Heading> {
    if let Some(h) = line.strip_prefix('#') {
        return Some(Heading::Marked(h.trim_start_matches('#').trim().to_owned()));
    }
    if bullet(line).is_some() {
        return None;
    }
    let underline = |l: &str| rule(l) && !l.starts_with('*');
    if next.is_some_and(underline) {
        return Some(Heading::Marked(line.to_owned()));
    }
    let capitals = line.chars().any(char::is_uppercase)
        && !line.chars().any(|c| c.is_lowercase() || c.is_ascii_digit());
    capitals.then(|| Heading::Capitals(line.to_owned()))
}

/// A heading for skills or languages, whose lines become skills.
fn is_skills(title: &str) -> bool {
    let t = title.to_lowercase();
    t.split(|c: char| !c.is_alphanumeric())
        .any(|w| ["skill", "skills", "language", "languages"].contains(&w))
        || ["技能", "語言", "语言"].iter().any(|w| t.contains(w))
}

/// Under a skills heading a line in capitals is mostly a skill (SQL, AUTOCAD). It is a heading if
/// it has a word that CV headings use, or if a line with dates follows, which no skill has.
fn ends_skills(line: &str, next: Option<&str>) -> bool {
    const WORDS: [&str; 42] = [
        "about",
        "academic",
        "achievements",
        "activities",
        "additional",
        "affiliations",
        "awards",
        "career",
        "certificates",
        "certifications",
        "competitions",
        "conferences",
        "contact",
        "courses",
        "education",
        "employment",
        "experience",
        "extracurricular",
        "hobbies",
        "honors",
        "honours",
        "interests",
        "internships",
        "involvement",
        "leadership",
        "memberships",
        "objective",
        "personal",
        "portfolio",
        "positions",
        "presentations",
        "profile",
        "projects",
        "publications",
        "qualifications",
        "referees",
        "references",
        "scholarships",
        "summary",
        "training",
        "volunteering",
        "work",
    ];
    is_skills(line)
        || next.is_some_and(|n| bullet(n).is_none() && trailing(n).is_some())
        || line
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| WORDS.contains(&w))
}

/// `===`, `---` or `***`: an underline or a horizontal rule.
fn rule(line: &str) -> bool {
    line.len() >= 3 && line.bytes().all(|b| matches!(b, b'=' | b'-' | b'*' | b'_'))
}

/// `- `, `* `, `+ `, `1. `, `1) `, or `•`, `·`, `▪`, with or without a space.
fn bullet(line: &str) -> Option<&str> {
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(m) {
            return Some(rest.trim());
        }
    }
    if let Some(rest) = line.strip_prefix(['•', '·', '▪']) {
        return Some(rest.trim());
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &line[digits..];
    if digits > 0 && (rest.starts_with(". ") || rest.starts_with(") ")) {
        return Some(rest[2..].trim());
    }
    None
}

/// Text copied from a PDF often has a bullet's mark on a line of its own: it belongs to the line
/// after it, or to nothing when that is a heading or has a mark itself.
fn join_marks(lines: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut mark = false;
    for (i, line) in lines.iter().copied().enumerate() {
        if matches!(line, "-" | "*" | "+" | "•" | "·" | "▪") {
            mark = true;
            continue;
        }
        let own = rule(line)
            || bullet(line).is_some()
            || matches!(
                heading(line, lines.get(i + 1).copied()),
                Some(Heading::Marked(_))
            );
        out.push(if std::mem::take(&mut mark) && !own {
            format!("• {line}")
        } else {
            line.to_owned()
        });
    }
    out
}

/// The lines read so far, by section.
#[derive(Default)]
struct Reading {
    out: Vec<Imported>,
    /// The last heading was only a line in capitals.
    capitals: bool,
}

impl Reading {
    /// The section being filled; lines before any heading go under "Imported".
    fn section(&mut self) -> &mut Imported {
        if self.out.is_empty() {
            self.start("Imported".into());
        }
        let last = self.out.len() - 1;
        &mut self.out[last]
    }

    fn start(&mut self, title: String) {
        self.out.push(Imported {
            title,
            records: Vec::new(),
        });
    }

    /// A line in capitals with nothing under it was no heading (a name at the top): it is kept as
    /// a record of the section before it.
    fn end_heading(&mut self) {
        if std::mem::take(&mut self.capitals)
            && let Some(s) = self.out.pop_if(|s| s.records.is_empty())
        {
            self.section().records.push(ImportedRecord {
                title: s.title,
                ..ImportedRecord::default()
            });
        }
    }
}

pub fn parse_text(text: &str) -> Vec<Imported> {
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let lines = join_marks(&lines);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut r = Reading::default();
    let mut bullet_records = false;
    for (i, line) in lines.iter().copied().enumerate() {
        if rule(line) {
            continue; // an underline or a horizontal rule
        }
        let next = lines.get(i + 1).copied();
        let in_skills = r.out.last().is_some_and(|s| is_skills(&s.title));
        let found = heading(line, next)
            .filter(|h| matches!(h, Heading::Marked(_)) || !in_skills || ends_skills(line, next));
        if let Some(h) = found {
            r.end_heading();
            let (Heading::Marked(title) | Heading::Capitals(title)) = &h;
            if !title.is_empty() {
                r.start(title.clone());
                r.capitals = matches!(h, Heading::Capitals(_));
            }
            continue;
        }
        let section = r.section();
        let skills = is_skills(&section.title);
        // A bullet is a line of the record above; bullets with no titled record above them (a list
        // of skills under a heading) are records of their own.
        match (bullet(line), section.records.last_mut()) {
            (Some(b), Some(record)) if !bullet_records => record.lines.push(b.to_owned()),
            (b, last) => {
                bullet_records = b.is_some();
                let text = b.unwrap_or(line);
                let dates = trailing(text).filter(|_| !skills);
                match (dates, last) {
                    // dates on a line of their own belong to the record above
                    (Some((title, starts, ends)), Some(last))
                        if title.is_empty() && last.starts.is_none() && last.lines.is_empty() =>
                    {
                        (last.starts, last.ends) = (Some(starts), ends);
                    }
                    (Some((title, starts, ends)), _) if !title.is_empty() => {
                        section.records.push(ImportedRecord {
                            title,
                            starts: Some(starts),
                            ends,
                            lines: Vec::new(),
                        });
                    }
                    _ => section.records.push(ImportedRecord {
                        title: text.to_owned(),
                        ..ImportedRecord::default()
                    }),
                }
            }
        }
    }
    r.end_heading();
    r.out.retain(|s| !s.records.is_empty());
    r.out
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

/// Which records the CV has already, for each section and record in `parsed`: the same title,
/// dates and lines (or the same skill and note) in the section it would go to.
pub fn already_there(conn: &Connection, parsed: &[Imported]) -> Result<Vec<Vec<bool>>> {
    let existing = sections(conn)?;
    parsed
        .iter()
        .map(|s| {
            let Some(to) = target(&existing, &s.title) else {
                return Ok(vec![false; s.records.len()]);
            };
            if to.kind == "skills" {
                let there = skills(conn, to.id)?;
                return Ok(s
                    .records
                    .iter()
                    .map(|r| {
                        let (name, note) = skill(r);
                        there.iter().any(|k| k.name == name && k.note == note)
                    })
                    .collect());
            }
            let mut there = entries(conn, to.id)?;
            for e in there.clone() {
                there.extend(roles(conn, e.id)?);
            }
            let same = |r: &ImportedRecord, e: &Entry| {
                e.title == r.title.trim()
                    && e.starts == r.starts
                    && e.ends == r.ends
                    && e.bullets == r.lines
            };
            Ok(s.records
                .iter()
                .map(|r| there.iter().any(|e| same(r, e)))
                .collect())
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
            .filter_map(|(r, there)| (!there).then_some(r))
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
        for r in new {
            if kind == "skills" {
                let (name, note) = skill(r);
                add_skill(&tx, id, &name, None, note.as_deref())?;
            } else {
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
    }
    tx.commit()?;
    Ok(report)
}

#[cfg(test)]
mod tests;
