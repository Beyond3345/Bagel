//! What the final grades entered so far count for: which ones a grading system doesn't know, what
//! changing it would do to them, and the credits they earned.

use std::collections::HashMap;

use rusqlite::Connection;

use super::{Band, Scale, parse_number, total};
use crate::Error;
use crate::courses::{self, Course};
use crate::{Result, study};

/// Final results without a grade, as stored and shown. A pass earns its credits; none of them
/// is in the average, except that a points scale with a failing grade counts a fail as that.
pub const PASS: &str = "Pass";
pub const FAIL: &str = "Fail";
pub const WITHDRAWN: &str = "Withdrawn";

/// Whether a final grade says only how the course ended.
pub fn ungraded(grade: &str) -> bool {
    [PASS, FAIL, WITHDRAWN].contains(&grade)
}

/// The grade that means failed: the one worth no points.
fn failing(bands: &[Band]) -> Option<&Band> {
    bands.iter().find(|b| b.points <= 0.0)
}

/// What a final grade is worth: its points, or the mark itself on WAM (which has no bands).
/// `None` when it isn't in the average.
pub(super) fn worth(grade: &str, bands: &[Band]) -> Option<f64> {
    if bands.is_empty() {
        return grade.trim().parse().ok();
    }
    bands
        .iter()
        .find(|b| b.grade == grade)
        .or_else(|| failing(bands).filter(|_| grade == FAIL))
        .map(|b| b.points)
}

/// Reads a course's final grade as the university gives it: a grade (`B+`, any case) or its
/// points (`3.3`), stored as the grade so the GPA counts it; on WAM, the mark (`78`). Or pass,
/// fail or withdrawn, where the scale has no grade of that name (`P` on the 7-point scale).
pub fn parse_final(input: &str, bands: &[Band]) -> Result<String> {
    let s = input.trim().trim_end_matches('%').trim();
    let number = parse_number(s);
    let in_scale = if bands.is_empty() {
        number
            .filter(|m| (0.0..=100.0).contains(m))
            .map(|_| s.replace(',', "."))
    } else {
        let by_points = || {
            let v = number?;
            bands.iter().find(|b| (b.points - v).abs() < 0.05)
        };
        bands
            .iter()
            .find(|b| b.grade.eq_ignore_ascii_case(s))
            .or_else(by_points)
            .map(|b| b.grade.clone())
    };
    let word = || match s.to_lowercase().as_str() {
        "p" | "pass" | "passed" => Some(PASS.to_owned()),
        "f" | "fail" | "failed" => Some(failing(bands).map_or(FAIL, |b| &b.grade).to_owned()),
        "w" | "wd" | "withdrawn" | "withdrew" => Some(WITHDRAWN.to_owned()),
        _ => None,
    };
    in_scale.or_else(word).ok_or_else(|| {
        if bands.is_empty() {
            return Error::Rule(
                "The final mark is a number from 0 to 100, or Pass, Fail or Withdrawn.".into(),
            );
        }
        let grades: Vec<&str> = bands.iter().map(|b| b.grade.as_str()).collect();
        Error::Rule(format!(
            "\u{201c}{s}\u{201d} isn't a grade here. Enter one of {}, its points, or Pass, Fail or Withdrawn.",
            grades.join(", ")
        ))
    })
}

/// A final grade that would count differently under another grading system.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    pub code: String,
    pub grade: String,
    pub from: Option<f64>,
    /// `None`: not in the new system, so the course would be left out of the average.
    pub to: Option<f64>,
}

/// The courses whose final grade another system's bands would leave out or give another value.
pub fn scale_change(conn: &Connection, then: &[Band]) -> Result<Vec<Changed>> {
    if study::scale(conn)?.is_none() {
        return Ok(Vec::new());
    }
    let now = study::bands(conn)?;
    let mut out = Vec::new();
    for t in courses::terms(conn)? {
        for c in courses::courses(conn, t.id)? {
            let Some(grade) = c.grade else { continue };
            let (from, to) = (worth(&grade, &now), worth(&grade, then));
            if from != to || (to.is_none() && !ungraded(&grade)) {
                out.push(Changed {
                    code: c.code,
                    grade,
                    from,
                    to,
                });
            }
        }
    }
    Ok(out)
}

/// The codes of the courses left out of the average because their final grade isn't in the
/// grading system now set. A pass, fail or withdrawal is left out by its nature.
pub fn left_out(conn: &Connection, list: &[Course]) -> Result<Vec<String>> {
    if study::scale(conn)?.is_none() {
        return Ok(Vec::new());
    }
    let bands = study::bands(conn)?;
    Ok(list
        .iter()
        .filter(|c| {
            c.grade
                .as_deref()
                .is_some_and(|g| !ungraded(g) && worth(g, &bands).is_none())
        })
        .map(|c| c.code.clone())
        .collect())
}

/// The credits of finished courses, and whether that is what was earned: a grade worth no points
/// is a fail, and a course passed twice counts once. One withdrawn from is neither. A WAM mark or a grade outside the scale
/// doesn't say whether it is a pass, so then the number is only the credits taken. Credits earned
/// before Bagel come on top (`study::before`).
pub fn credits(conn: &Connection, list: &[Course]) -> Result<(f64, bool)> {
    let (credits, earned) = in_bagel(conn, list)?;
    let before = study::before(conn)?.map_or(0.0, |b| b.credits);
    Ok((total([credits, before]), earned))
}

fn in_bagel(conn: &Connection, list: &[Course]) -> Result<(f64, bool)> {
    let scale = study::scale(conn)?;
    let bands = study::bands(conn)?;
    let finished = || {
        list.iter()
            .filter_map(|c| c.grade.as_deref().map(|g| (c, g)))
            .filter(|(_, g)| *g != WITHDRAWN)
    };
    let taken = total(finished().map(|(c, _)| c.credits));
    if scale.is_none_or(|s| s == Scale::Wam) {
        return Ok((taken, false));
    }
    let mut passed: HashMap<&str, f64> = HashMap::new();
    for (c, grade) in finished() {
        let pass = match worth(grade, &bands) {
            Some(points) => points > 0.0,
            None if ungraded(grade) => grade == PASS,
            None => return Ok((taken, false)),
        };
        if pass {
            let credits = passed.entry(&c.code).or_default();
            *credits = credits.max(c.credits);
        }
    }
    Ok((total(passed.into_values()), true))
}
