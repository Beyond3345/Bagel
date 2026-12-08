//! How the user's university counts, set on first run: the calendar, the month Term 1 starts,
//! and the grading system with its bands.

use chrono::Datelike;
use rusqlite::{Connection, OptionalExtension, params};

use crate::calendar::{self, Calendar, YearStart};
use crate::courses::{self, Course};
use crate::grades::{self, Band, Gpa, GpaCourse, Scale};
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Study {
    pub calendar: Calendar,
    pub year_start: YearStart,
    pub scale: Scale,
}

pub fn study(conn: &Connection) -> Result<Option<Study>> {
    let row: Option<(String, i64, String)> = conn
        .query_row(
            "SELECT calendar, year_start, scale FROM study WHERE id = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(row.and_then(|(c, y, s)| {
        Some(Study {
            calendar: if c == "trimester" {
                Calendar::Trimester
            } else {
                Calendar::Semester
            },
            year_start: if y == 9 {
                YearStart::September
            } else {
                YearStart::February
            },
            scale: Scale::from_key(&s)?,
        })
    }))
}

/// First run: stores the choices, the scale's starting bands, and the terms of the academic
/// year that contains `today`, named under `year` (for example "Year 2").
pub fn first_run(conn: &Connection, s: Study, year: &str, today: chrono::NaiveDate) -> Result<()> {
    let year = year.trim();
    if year.is_empty() {
        return Err(Error::Rule(
            "Name your current year, for example Year 1.".into(),
        ));
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO study (id, calendar, year_start, scale) VALUES (1, ?1, ?2, ?3)",
        params![
            match s.calendar {
                Calendar::Semester => "semester",
                Calendar::Trimester => "trimester",
            },
            match s.year_start {
                YearStart::February => 2,
                YearStart::September => 9,
            },
            s.scale.key()
        ],
    )?;
    tx.execute("DELETE FROM grade_bands", [])?;
    for b in s.scale.preset_bands() {
        tx.execute(
            "INSERT INTO grade_bands (grade, from_percent, points) VALUES (?1, ?2, ?3)",
            params![b.grade, b.from, b.points],
        )?;
    }
    let start_month = match s.year_start {
        YearStart::February => 2,
        YearStart::September => 9,
    };
    let first = if today.month() >= start_month {
        today.year()
    } else {
        today.year() - 1
    };
    for t in calendar::year_terms(s.calendar, s.year_start, first) {
        crate::courses::add_term(&tx, year, &t.name, Some(t.starts), Some(t.ends))?;
    }
    tx.commit()?;
    Ok(())
}

/// The bands, highest first. Empty for WAM.
pub fn bands(conn: &Connection) -> Result<Vec<Band>> {
    let mut st = conn.prepare(
        "SELECT grade, from_percent, points FROM grade_bands ORDER BY from_percent DESC",
    )?;
    Ok(st
        .query_map([], |r| {
            Ok(Band {
                grade: r.get(0)?,
                from: r.get(1)?,
                points: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// GPA (or WAM) over `list`: final grades where entered, otherwise the mark so far, which
/// makes the result "projected". `None` before anything is marked or set up.
pub fn gpa(conn: &Connection, list: &[Course]) -> Result<Option<(Scale, Gpa)>> {
    let Some(s) = study(conn)? else {
        return Ok(None);
    };
    let mut so_far = Vec::with_capacity(list.len());
    for c in list {
        so_far.push(courses::standing(conn, c.id)?.so_far);
    }
    let input: Vec<GpaCourse> = list
        .iter()
        .zip(&so_far)
        .map(|(c, p)| GpaCourse {
            credits: c.credits,
            final_grade: c.grade.as_deref(),
            projected: *p,
        })
        .collect();
    let g = if s.scale == Scale::Wam {
        grades::wam(&input)
    } else {
        grades::gpa(&input, &bands(conn)?)
    };
    Ok(g.map(|g| (s.scale, g)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn first_run_fills_the_year() {
        let conn = crate::db::open_in_memory().unwrap();
        assert_eq!(study(&conn).unwrap(), None);
        let s = Study {
            calendar: Calendar::Trimester,
            year_start: YearStart::September,
            scale: Scale::FourThree,
        };
        // January belongs to the academic year that started the September before.
        first_run(
            &conn,
            s,
            "Year 1",
            NaiveDate::from_ymd_opt(2027, 1, 10).unwrap(),
        )
        .unwrap();
        assert_eq!(study(&conn).unwrap(), Some(s));
        let terms = crate::courses::terms(&conn).unwrap();
        assert_eq!(terms.len(), 3);
        assert_eq!(terms[0].starts, NaiveDate::from_ymd_opt(2026, 9, 1));
        assert_eq!(bands(&conn).unwrap()[0].grade, "A+");
        let step = crate::steps::add_step(&conn, 1, "x");
        assert!(step.is_err(), "steps need an assessment");
        assert_eq!(gpa(&conn, &[]).unwrap(), None);
    }
}
