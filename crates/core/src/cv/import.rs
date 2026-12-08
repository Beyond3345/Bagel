//! Import an existing CV from .txt, .md or .docx: headings become sections, other lines become
//! records, and bullets become a record's lines. The result is shown before it is added.

use std::path::Path;

use rusqlite::Connection;

use super::{EntryInput, add_entry, add_section, sections};
use crate::{Error, Result};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportedRecord {
    pub title: String,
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
    pub records: usize,
}

/// Reads a CV file by its extension.
pub fn parse_file(path: &Path) -> Result<Vec<Imported>> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let unreadable = || {
        Error::Rule(format!(
            "{} could not be read. Check it still exists and choose it again.",
            path.display()
        ))
    };
    match ext.as_str() {
        "txt" | "md" | "markdown" => Ok(parse_text(
            &std::fs::read_to_string(path).map_err(|_| unreadable())?,
        )),
        "docx" => {
            let bytes = std::fs::read(path).map_err(|_| unreadable())?;
            let xml = zip_entry(&bytes, "word/document.xml").ok_or_else(|| {
                Error::Rule(
                    "This .docx could not be opened. Open it in Word, save it again as .docx, and \
                     import that copy."
                        .into(),
                )
            })?;
            Ok(parse_text(&docx_text(&String::from_utf8_lossy(&xml))))
        }
        _ => Err(Error::Rule(
            "Bagel imports .txt, .md and .docx files. Save the CV as one of those first.".into(),
        )),
    }
}

/// A Markdown heading (`#`), a heading underlined with `===` or `---`, or a line in capitals.
fn heading(line: &str, next: Option<&str>) -> Option<String> {
    if let Some(h) = line.strip_prefix('#') {
        return Some(h.trim_start_matches('#').trim().to_owned());
    }
    if bullet(line).is_some() {
        return None;
    }
    let underline = |l: &str| rule(l) && !l.starts_with('*');
    let capitals = line.chars().any(char::is_uppercase) && !line.chars().any(char::is_lowercase);
    (next.is_some_and(underline) || capitals).then(|| line.to_owned())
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

pub fn parse_text(text: &str) -> Vec<Imported> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let mut out: Vec<Imported> = Vec::new();
    let mut i = 0;
    let mut bullet_records = false;
    while i < lines.len() {
        let line = lines[i];
        let next = lines.get(i + 1).copied();
        i += 1;
        if rule(line) {
            continue; // an underline or a horizontal rule
        }
        if let Some(title) = heading(line, next) {
            if !title.is_empty() {
                out.push(Imported {
                    title,
                    records: Vec::new(),
                });
            }
            continue;
        }
        if out.is_empty() {
            out.push(Imported {
                title: "Imported".into(),
                records: Vec::new(),
            });
        }
        let Some(section) = out.last_mut() else {
            continue;
        };
        // A bullet is a line of the record above; bullets with no titled record above them (a list
        // of skills under a heading) are records of their own.
        match (bullet(line), section.records.last_mut()) {
            (Some(b), Some(record)) if !bullet_records => record.lines.push(b.to_owned()),
            (b, _) => {
                bullet_records = b.is_some();
                section.records.push(ImportedRecord {
                    title: b.unwrap_or(line).to_owned(),
                    lines: Vec::new(),
                });
            }
        }
    }
    out.retain(|s| !s.records.is_empty());
    out
}

/// Adds what was parsed: a section of the same name (case ignored) is reused, others are added to
/// the main column.
pub fn add_imported(conn: &Connection, parsed: &[Imported]) -> Result<ImportReport> {
    let tx = conn.unchecked_transaction()?;
    let mut report = ImportReport::default();
    for s in parsed {
        let existing = sections(&tx)?
            .into_iter()
            .find(|e| e.title.to_lowercase() == s.title.trim().to_lowercase());
        let id = match existing {
            Some(e) if e.kind == "entries" => e.id,
            Some(_) => add_section(&tx, &format!("{} (imported)", s.title), "entries", false)?,
            None => {
                report.sections += 1;
                add_section(&tx, &s.title, "entries", false)?
            }
        };
        for r in &s.records {
            add_entry(
                &tx,
                id,
                &EntryInput {
                    title: r.title.clone(),
                    bullets: r.lines.clone(),
                    ..EntryInput::default()
                },
            )?;
            report.records += 1;
        }
    }
    tx.commit()?;
    Ok(report)
}

// ---- .docx: a zip holding word/document.xml

fn le(bytes: &[u8], at: usize, len: usize) -> Option<usize> {
    let b = bytes.get(at..at + len)?;
    Some(b.iter().rev().fold(0, |n, &x| (n << 8) | usize::from(x)))
}

/// One file out of a zip: stored or deflated, found through the central directory.
fn zip_entry(bytes: &[u8], want: &str) -> Option<Vec<u8>> {
    let end = (0..=bytes.len().checked_sub(22)?)
        .rev()
        .find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let mut p = le(bytes, end + 16, 4)?;
    for _ in 0..le(bytes, end + 10, 2)? {
        if le(bytes, p, 4)? != 0x0201_4b50 {
            return None;
        }
        let (name_len, extra, comment) = (
            le(bytes, p + 28, 2)?,
            le(bytes, p + 30, 2)?,
            le(bytes, p + 32, 2)?,
        );
        if bytes.get(p + 46..p + 46 + name_len)? == want.as_bytes() {
            let (method, size, local) = (
                le(bytes, p + 10, 2)?,
                le(bytes, p + 20, 4)?,
                le(bytes, p + 42, 4)?,
            );
            let start = local + 30 + le(bytes, local + 26, 2)? + le(bytes, local + 28, 2)?;
            let data = bytes.get(start..start + size)?;
            return match method {
                0 => Some(data.to_vec()),
                8 => miniz_oxide::inflate::decompress_to_vec(data).ok(),
                _ => None,
            };
        }
        p += 46 + name_len + extra + comment;
    }
    None
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';') else { break };
        let entity = &rest[1..semi];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .map_or_else(
                    || entity.strip_prefix('#').and_then(|d| d.parse().ok()),
                    |h| u32::from_str_radix(h, 16).ok(),
                )
                .and_then(char::from_u32),
        };
        if let Some(c) = c {
            out.push(c);
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The paragraphs of `document.xml` as Markdown lines: a Heading style becomes `# `, a numbered or
/// bulleted paragraph `- `.
fn docx_text(xml: &str) -> String {
    let (mut out, mut para, mut style) = (String::new(), String::new(), String::new());
    let (mut list, mut in_text) = (false, false);
    let mut rest = xml;
    while let Some(lt) = rest.find('<') {
        if in_text {
            para.push_str(&unescape(&rest[..lt]));
        }
        let Some(gt) = rest[lt..].find('>') else {
            break;
        };
        let tag = &rest[lt + 1..lt + gt];
        rest = &rest[lt + gt + 1..];
        let name = tag
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or_default();
        match name {
            "w:p" => {
                para.clear();
                style.clear();
                list = false;
            }
            "/w:p" => {
                let text = para.trim();
                if !text.is_empty() {
                    let lower = style.to_lowercase();
                    if lower.starts_with("heading") {
                        out.push_str("# ");
                    } else if list || lower.starts_with("list") {
                        out.push_str("- ");
                    }
                    out.push_str(text);
                    out.push('\n');
                }
                para.clear();
            }
            "w:pStyle" => {
                style.clear();
                style.push_str(
                    tag.split("w:val=\"")
                        .nth(1)
                        .and_then(|v| v.split('"').next())
                        .unwrap_or_default(),
                );
            }
            "w:numPr" => list = true,
            "w:t" => in_text = !tag.ends_with('/'),
            "/w:t" => in_text = false,
            "w:tab" => para.push('\t'),
            "w:br" => para.push(' '),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests;
