//! What the final grades entered so far count for: which ones a grading system doesn't know, what
//! changing it would do to them, and the credits they earned.

use std::collections::HashMap;

use rusqlite::Connection;

use super::{Band, Scale, total};
use crate::courses::{self, Course};
use crate::{Result, study};

/// What a final grade is worth: its points, or the mark itself on WAM. `None` when the grading
/// system doesn't have it.
fn worth(grade: &str, scale: Scale, bands: &[Band]) -> Option<f64> {
    if scale == Scale::Wam {
        return grade.trim().parse().ok();
    }
    bands.iter().find(|b| b.grade == grade).map(|b| b.points)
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

/// The courses whose final grade changing to `new` would leave out or give another value.
pub fn scale_change(conn: &Connection, new: Scale) -> Result<Vec<Changed>> {
    let Some(old) = study::scale(conn)? else {
        return Ok(Vec::new());
    };
    let (now, then) = (study::bands(conn)?, new.preset_bands());
    let mut out = Vec::new();
    for t in courses::terms(conn)? {
        for c in courses::courses(conn, t.id)? {
            let Some(grade) = c.grade else { continue };
            let (from, to) = (worth(&grade, old, &now), worth(&grade, new, &then));
            if to.is_none() || from != to {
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
/// grading system now set.
pub fn left_out(conn: &Connection, list: &[Course]) -> Result<Vec<String>> {
    let Some(scale) = study::scale(conn)? else {
        return Ok(Vec::new());
    };
    let bands = study::bands(conn)?;
    Ok(list
        .iter()
        .filter(|c| {
            c.grade
                .as_deref()
                .is_some_and(|g| worth(g, scale, &bands).is_none())
        })
        .map(|c| c.code.clone())
        .collect())
}

/// The credits of finished courses, and whether that is what was earned: a grade worth no points
/// is a fail, and a course passed twice counts once. A WAM mark or a grade outside the scale
/// doesn't say whether it is a pass, so then the number is only the credits taken.
pub fn credits(conn: &Connection, list: &[Course]) -> Result<(f64, bool)> {
    let scale = study::scale(conn)?;
    let bands = study::bands(conn)?;
    let finished = || {
        list.iter()
            .filter_map(|c| c.grade.as_deref().map(|g| (c, g)))
    };
    let taken = total(finished().map(|(c, _)| c.credits));
    let Some(scale) = scale.filter(|s| *s != Scale::Wam) else {
        return Ok((taken, false));
    };
    let mut passed: HashMap<&str, f64> = HashMap::new();
    for (c, grade) in finished() {
        match worth(grade, scale, &bands) {
            None => return Ok((taken, false)),
            Some(points) if points > 0.0 => {
                let credits = passed.entry(&c.code).or_default();
                *credits = credits.max(c.credits);
            }
            Some(_) => {}
        }
    }
    Ok((total(passed.into_values()), true))
}
