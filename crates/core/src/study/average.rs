//! The averages: a term's or a year's, and the cumulative one with retakes and earlier results.

use std::collections::HashMap;

use rusqlite::Connection;

use super::{bands, scale};
use crate::courses::{self, Course};
use crate::grades::{Gpa, GpaCourse, Scale, Sum, parse_number};
use crate::{Error, Result, settings};

/// Which attempts at a course taken more than once count in the cumulative average.
const RETAKES: &str = "gpa.retakes";
/// Credits, average and grading system of the results from before Bagel, like `60;3.42;4.3`.
const BEFORE: &str = "gpa.before";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Retakes {
    #[default]
    All,
    Latest,
    Best,
}

impl Retakes {
    pub const ALL: [Self; 3] = [Self::All, Self::Latest, Self::Best];

    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Latest => "latest",
            Self::Best => "best",
        }
    }
}

pub fn retakes(conn: &Connection) -> Result<Retakes> {
    let key = settings::get(conn, RETAKES)?;
    let is = |r: &Retakes| Some(r.key()) == key.as_deref();
    Ok(Retakes::ALL.into_iter().find(is).unwrap_or_default())
}

pub fn set_retakes(conn: &Connection, r: Retakes) -> Result<()> {
    settings::set(conn, RETAKES, Some(r.key()))
}

/// What was finished before Bagel, as the transcript sums it up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Before {
    pub credits: f64,
    pub average: f64,
    /// The average is of the grading system now set; one of another system counts for nothing.
    pub counts: bool,
}

pub fn before(conn: &Connection) -> Result<Option<Before>> {
    let Some(text) = settings::get(conn, BEFORE)? else {
        return Ok(None);
    };
    let mut parts = text.split(';');
    let mut number = || parts.next().and_then(parse_number);
    let (Some(credits), Some(average)) = (number(), number()) else {
        return Ok(None);
    };
    let key = scale(conn)?.map(Scale::key);
    Ok(Some(Before {
        credits,
        average,
        counts: key == parts.next(),
    }))
}

/// Saves the credits and the average as typed; both empty for none.
pub fn set_before(conn: &Connection, credits: &str, average: &str) -> Result<()> {
    // emptied, not removed: a key deleted on one device stays deleted
    if credits.trim().is_empty() && average.trim().is_empty() {
        return settings::set(conn, BEFORE, Some(""));
    }
    let scale =
        scale(conn)?.ok_or_else(|| Error::Rule("Finish the first-run setup first.".into()))?;
    let credits = crate::grades::parse_credits(credits)?;
    let most = match scale {
        Scale::Wam => 100.0,
        _ => bands(conn)?.iter().map(|b| b.points).fold(0.0, f64::max),
    };
    let average = parse_number(average.trim().trim_end_matches('%'))
        .filter(|a| (0.0..=most).contains(a))
        .ok_or_else(|| {
            Error::Rule(format!(
                "Enter the {} for those credits as a number from 0 to {most}.",
                scale.word()
            ))
        })?;
    let text = format!("{credits};{average};{}", scale.key());
    settings::set(conn, BEFORE, Some(&text))
}

/// Each course's credits, final grade and mark so far.
fn results<'a>(conn: &Connection, list: &'a [Course]) -> Result<Vec<GpaCourse<'a>>> {
    let result = |c: &'a Course| {
        Ok(GpaCourse {
            credits: c.credits,
            final_grade: c.grade.as_deref(),
            projected: courses::standing(conn, c.id)?.so_far,
        })
    };
    list.iter().map(result).collect()
}

/// GPA (or WAM) over `list`, such as a term: final grades where entered, otherwise the mark so
/// far, which makes the result "projected". `None` before anything is marked or set up.
pub fn gpa(conn: &Connection, list: &[Course]) -> Result<Option<(Scale, Gpa)>> {
    let Some(scale) = scale(conn)? else {
        return Ok(None);
    };
    let sum = Sum::of(&results(conn, list)?, scale, &bands(conn)?);
    Ok(sum.average().map(|g| (scale, g)))
}

/// The same over every course, earliest term first, with the attempts that count and what was
/// finished before Bagel. Without either setting it is `gpa`.
pub fn cumulative(conn: &Connection, all: &[Course]) -> Result<Option<(Scale, Gpa)>> {
    let Some(scale) = scale(conn)? else {
        return Ok(None);
    };
    let bands = bands(conn)?;
    let mut results = results(conn, all)?;
    let which = retakes(conn)?;
    if which != Retakes::All {
        // by code, as `grades::credits` does; an attempt without a result never counts
        let mut counts: HashMap<&str, (usize, f64)> = HashMap::new();
        for (i, (c, r)) in all.iter().zip(&results).enumerate() {
            let Some(worth) = r.worth(scale, &bands) else {
                continue;
            };
            let best = counts.entry(&c.code).or_insert((i, worth));
            if which == Retakes::Latest || worth > best.1 {
                *best = (i, worth);
            }
        }
        let mut i = 0;
        results.retain(|_| {
            i += 1;
            counts.values().any(|(at, _)| at + 1 == i)
        });
    }
    let mut sum = Sum::of(&results, scale, &bands);
    if let Some(b) = before(conn)?.filter(|b| b.counts) {
        sum.add(b.average, b.credits);
    }
    Ok(sum.average().map(|g| (scale, g)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{CourseInput, TermInput};

    #[test]
    fn retakes_and_earlier_results_count_as_chosen() {
        let c = crate::db::open_in_memory().unwrap();
        let terms: Vec<_> = (["Term 1", "Term 2", "Term 3"].iter().zip([1, 4, 9]))
            .map(|(name, month)| TermInput {
                year: "Year 1".into(),
                name: (*name).into(),
                starts: chrono::NaiveDate::from_ymd_opt(2027, month, 1),
                ends: chrono::NaiveDate::from_ymd_opt(2027, month + 2, 20),
                ..Default::default()
            })
            .collect();
        let terms = crate::study::first_run(&c, Scale::Four, &terms).unwrap();
        let add = |term: usize, code: &str, grade: &str| {
            let input = CourseInput {
                code: code.into(),
                name: "N".into(),
                credits: 3.0,
                ..Default::default()
            };
            let id = courses::add_course(&c, terms[term], &input).unwrap();
            courses::set_final_grade(&c, id, Some(grade)).unwrap();
        };
        add(0, "AA100", "B");
        add(0, "BB100", "A");
        add(1, "AA100", "D");
        add(2, "AA100", "Withdrawn");
        let all: Vec<_> = terms
            .iter()
            .flat_map(|t| courses::courses(&c, *t).unwrap())
            .collect();
        let value = || cumulative(&c, &all).unwrap().unwrap().1.value;
        // nothing set: to the last bit what `gpa` says
        assert_eq!(cumulative(&c, &all).unwrap(), gpa(&c, &all).unwrap());
        assert!((value() - 8.0 / 3.0).abs() < 1e-9);
        set_retakes(&c, Retakes::Latest).unwrap();
        assert!((value() - 2.5).abs() < 1e-9, "D, not the withdrawal");
        set_retakes(&c, Retakes::Best).unwrap();
        assert!((value() - 3.5).abs() < 1e-9);

        let credits = || crate::grades::credits(&c, &all).unwrap();
        assert_eq!(credits(), (6.0, true));
        for (credits, average) in [("60", ""), ("", "3"), ("60", "4.1"), ("0", "3")] {
            assert!(
                set_before(&c, credits, average).is_err(),
                "{credits} {average}"
            );
        }
        set_before(&c, "54", "3,0").unwrap();
        assert!((value() - (3.5 * 6.0 + 3.0 * 54.0) / 60.0).abs() < 1e-9);
        assert_eq!(credits(), (60.0, true));
        // an average of another system says nothing in this one, the credits stay
        crate::study::set_scale(&c, Scale::Wam).unwrap();
        assert!(!before(&c).unwrap().unwrap().counts);
        assert_eq!(cumulative(&c, &all).unwrap(), None);
        set_before(&c, "", " ").unwrap();
        assert_eq!(before(&c).unwrap(), None);
    }
}
