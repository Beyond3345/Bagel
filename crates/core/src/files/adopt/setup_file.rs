//! `bagel-setup.txt`: what an agent or the user writes at the top of the folder for the import,
//! about the whole of it: the grading system, and each term's names and dates.

use std::path::Path;

use chrono::NaiveDate;
use rusqlite::Connection;

use super::{Added, course_file, is_second, term_name};
use crate::courses::{self, TermInput};
use crate::grades::{Band, Scale, parse_number};
use crate::{Error, Result, study};

/// The file at the top of the folder (docs/agent-folder-guide.md).
pub const SETUP_FILE: &str = "bagel-setup.txt";

/// What `bagel-setup.txt` says.
#[derive(Clone, Debug, Default)]
pub struct SetupFile {
    pub grading: Option<Grading>,
    pub terms: Vec<SetupTerm>,
    /// Lines that couldn't be read, or why the file couldn't be, shown before importing.
    pub problems: Vec<String>,
}

/// A grading system with its bands, highest first; none on WAM.
#[derive(Clone, Debug)]
pub struct Grading {
    pub scale: Scale,
    pub bands: Vec<Band>,
    /// The file gives bands of its own; without, ones edited in Bagel stay.
    pub own_bands: bool,
}

/// One line of the terms' table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetupTerm {
    /// `Y2T1` as (2, 1).
    pub term: (u32, u32),
    pub year: Option<String>,
    pub name: Option<String>,
    pub dates: TermDates,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermDates {
    pub starts: Option<NaiveDate>,
    pub ends: Option<NaiveDate>,
    pub exams: Option<(NaiveDate, NaiveDate)>,
}

impl SetupFile {
    /// The line for a term's folder (`Y2T1`, `y2 t1`).
    pub fn term(&self, folder: &str) -> Option<&SetupTerm> {
        let term = term_name(folder).filter(|_| !is_second(folder))?;
        self.terms.iter().find(|t| t.term == term)
    }
}

/// `4.0`, `4.3`, `7-point`, `WAM`.
fn scale_named(s: &str) -> Option<Scale> {
    match s.to_lowercase().as_str() {
        "4" | "4.0" => Some(Scale::Four),
        "4.3" => Some(Scale::FourThree),
        "7" | "7.0" | "7-point" | "7 point" => Some(Scale::Seven),
        "wam" => Some(Scale::Wam),
        _ => None,
    }
}

/// `A+ 90 4.3`: a grade, its lowest percentage and its points.
fn band(s: &str) -> Option<Band> {
    let [grade, from, points] = s.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    let from = parse_number(from.trim_end_matches('%'))?;
    let points = parse_number(points)?;
    ((0.0..=100.0).contains(&from) && points >= 0.0).then(|| Band {
        grade: grade.into(),
        from,
        points,
    })
}

/// Reads the file's text. Lines starting with `#` are comments.
pub fn parse_setup_file(text: &str) -> SetupFile {
    let mut f = SetupFile::default();
    let mut bands = Vec::new();
    for line in text.lines().map(str::trim) {
        if !line.chars().any(char::is_alphanumeric) || line.starts_with('#') {
            continue;
        }
        if line.contains('|') {
            match term_row(line) {
                Some(Ok((t, problems))) => {
                    f.problems.extend(problems);
                    if f.terms.iter().any(|o| o.term == t.term) {
                        f.problems
                            .push(format!("a second line for one term: {line}"));
                    } else {
                        f.terms.push(t);
                    }
                }
                Some(Err(e)) => f.problems.push(e),
                None => {}
            }
            continue;
        }
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.trim();
        match key.trim().to_lowercase().as_str() {
            "grading" => match scale_named(value) {
                Some(scale) => {
                    f.grading = Some(Grading {
                        scale,
                        bands: scale.preset_bands(),
                        own_bands: false,
                    });
                }
                None => f
                    .problems
                    .push(format!("grading: {value} is not 4.0, 4.3, 7-point or WAM")),
            },
            "band" => bands.push(value),
            _ => f.problems.push(format!("unknown line: {line}")),
        }
    }
    // after every line, so the order of the two doesn't matter
    let mut named: Vec<String> = Vec::new();
    for value in bands {
        match (band(value), f.grading.as_mut()) {
            (_, None) => f.problems.push(format!(
                "band: {value} needs a grading: line that Bagel can read"
            )),
            (None, _) => f.problems.push(format!(
                "band: {value} is not a grade, its lowest mark and its points, such as A+ 90 4.3"
            )),
            (Some(b), Some(_)) if named.contains(&b.grade.to_lowercase()) => {
                f.problems
                    .push(format!("band: {value} is a second line for {}", b.grade));
            }
            (Some(b), Some(g)) => {
                named.push(b.grade.to_lowercase());
                match g
                    .bands
                    .iter_mut()
                    .find(|h| h.grade.eq_ignore_ascii_case(&b.grade))
                {
                    Some(h) => {
                        (h.from, h.points) = (b.from, b.points);
                        g.own_bands = true;
                    }
                    None => f.problems.push(format!(
                        "band: {} is not a grade in this grading system",
                        b.grade
                    )),
                }
            }
        }
    }
    if let Some(g) = &mut f.grading {
        g.bands.sort_by(|a, b| b.from.total_cmp(&a.from));
        if let Some(why) = wrong_order(&g.bands) {
            f.problems.push(format!(
                "band: {why}, so the usual bands are used instead of these"
            ));
            (g.bands, g.own_bands) = (g.scale.preset_bands(), false);
        }
    }
    f
}

/// Why bands, highest first, can't be right: a lower mark with more points, or marks without a grade.
fn wrong_order(bands: &[Band]) -> Option<String> {
    let falls = bands
        .array_windows()
        .find(|[high, low]| high.from > low.from && high.points < low.points);
    if let Some([high, low]) = falls {
        return Some(format!(
            "{} from {}% has more points than {} from {}%",
            low.grade, low.from, high.grade, high.from
        ));
    }
    let last = bands.last().filter(|b| b.from > 0.0)?;
    Some(format!("marks below {}% have no grade", last.from))
}

/// `| Y1T1 | Year 1 | Semester 1 | starts | ends | exams from | exams to |`; `None` for the header.
/// A date that can't be read is left out and named beside the term.
fn term_row(line: &str) -> Option<std::result::Result<(SetupTerm, Vec<String>), String>> {
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    let mut cells = line.split('|').map(str::trim);
    let folder = cells.next().unwrap_or_default();
    if folder.eq_ignore_ascii_case("folder") || folder.eq_ignore_ascii_case("term") {
        return None;
    }
    let Some(term) = term_name(folder).filter(|_| !is_second(folder)) else {
        return Some(Err(format!("{folder} is not a term folder such as Y1T1")));
    };
    let mut text = || cells.next().filter(|c| !c.is_empty()).map(str::to_owned);
    let (year, name) = (text(), text());
    let mut problems = Vec::new();
    let mut date = |what: &str| {
        let c = text()?;
        let d = crate::dates::is_date(&c)
            .then(|| c.parse::<NaiveDate>().ok())
            .flatten();
        if d.is_none() {
            problems.push(format!(
                "{folder}: {what} {c} is not a date like 2025-09-01"
            ));
        }
        d
    };
    let (starts, ends) = (date("Starts"), date("Ends"));
    let (from, to) = (date("Exams from"), date("Exams to"));
    let exams = from.zip(to);
    if exams.is_none() && problems.is_empty() && (from.is_some() || to.is_some()) {
        problems.push(format!("{folder}: exams need both a first and a last day"));
    }
    // named here, before the import: with dates it refuses, work due "5 Oct" lands in another year
    let mut dates = TermDates {
        starts,
        ends,
        exams,
    };
    if starts.zip(ends).is_some_and(|(s, e)| e < s) {
        problems.push(format!("{folder}: Ends is before Starts"));
        (dates.starts, dates.ends) = (None, None);
    }
    if let Some((from, to)) = exams {
        let outside = dates.starts.is_some_and(|s| from < s) || dates.ends.is_some_and(|e| to > e);
        if to < from {
            problems.push(format!("{folder}: Exams to is before Exams from"));
            dates.exams = None;
        } else if outside {
            problems.push(format!(
                "{folder}: the exams are outside the term (Ends includes the exams)"
            ));
            dates.exams = None;
        }
    }
    if let Some(more) = text() {
        problems.push(format!("{folder}: {more} is after the last column"));
    }
    Some(Ok((
        SetupTerm {
            term,
            year,
            name,
            dates,
        },
        problems,
    )))
}

/// The folder's `bagel-setup.txt`, or `None` when it has none. One that is there but can't be
/// read says why.
pub fn read_setup_file(root: &Path) -> Option<SetupFile> {
    course_file::read_text(&root.join(SETUP_FILE)).map(|r| match r {
        Ok(text) => parse_setup_file(&text),
        Err(why) => SetupFile {
            problems: vec![format!("the file can't be used: {why}")],
            ..SetupFile::default()
        },
    })
}

/// Gives a term the dates it doesn't have. Dates already in Bagel stay; ones that differ, or that
/// Bagel refuses, are listed.
pub(super) fn add_dates(
    conn: &Connection,
    id: i64,
    folder: &str,
    d: TermDates,
    added: &mut Added,
) -> Result<()> {
    let have = courses::terms(conn)?.into_iter().find(|t| t.id == id);
    let have = have.ok_or_else(|| Error::Rule("That term no longer exists.".into()))?;
    let mut term = TermInput {
        year: have.year,
        name: have.name,
        starts: have.starts,
        ends: have.ends,
        exams: have.exams,
    };
    let mut set = false;
    let mut kept = false;
    if d.starts.is_some() || d.ends.is_some() {
        let new = TermInput {
            starts: term.starts.or(d.starts),
            ends: term.ends.or(d.ends),
            ..term.clone()
        };
        kept |= d.starts.is_some_and(|s| new.starts != Some(s))
            || d.ends.is_some_and(|e| new.ends != Some(e));
        if new != term {
            match courses::update_term(conn, id, &new) {
                Ok(()) => (term, set) = (new, true),
                Err(e) => added.problems.push(format!("{folder}: {e}")),
            }
        }
    }
    // on its own, so a wrong exam period doesn't lose the term's dates
    if let Some(exams) = d.exams {
        kept |= term.exams.is_some_and(|e| e != exams);
        if term.exams.is_none() {
            term.exams = Some(exams);
            match courses::update_term(conn, id, &term) {
                Ok(()) => set = true,
                Err(e) => added.problems.push(format!("{folder}: {e}")),
            }
        }
    }
    added.dated += usize::from(set);
    if kept {
        added.problems.push(format!(
            "{folder}: Bagel keeps the dates it has, which differ from {SETUP_FILE}"
        ));
    }
    Ok(())
}

/// The dates a term has now.
pub(super) fn dates_of(conn: &Connection, term: i64) -> Result<TermDates> {
    let t = courses::terms(conn)?.into_iter().find(|t| t.id == term);
    Ok(t.map_or_else(TermDates::default, |t| TermDates {
        starts: t.starts,
        ends: t.ends,
        exams: t.exams,
    }))
}

/// Whether using `g` would change anything: another grading system, or bands of its own that differ.
pub fn grading_differs(conn: &Connection, g: &Grading) -> Result<bool> {
    let row = |b: &Band| (b.grade.clone(), b.from.to_bits(), b.points.to_bits());
    let sorted = |bands: &[Band]| {
        let mut v: Vec<_> = bands.iter().map(row).collect();
        v.sort();
        v
    };
    Ok(study::scale(conn)? != Some(g.scale)
        || (g.own_bands && sorted(&study::bands(conn)?) != sorted(&g.bands)))
}
