//! The grades of the scale, edited to the university's handbook.

use rusqlite::{Connection, params};

use super::bands;
use crate::{Error, Result};

fn check_numbers(grade: &str, from: f64, points: f64) -> Result<()> {
    if !(0.0..=100.0).contains(&from) {
        return Err(Error::Rule(format!(
            "{grade}'s lowest mark must be between 0 and 100."
        )));
    }
    if !points.is_finite() || points < 0.0 {
        return Err(Error::Rule(format!("{grade}'s points must be 0 or more.")));
    }
    Ok(())
}

/// Settings: one band edited to the university's handbook (its lowest percentage and points).
pub fn set_band(conn: &Connection, grade: &str, from: f64, points: f64) -> Result<()> {
    check_numbers(grade, from, points)?;
    if conn.execute(
        "UPDATE grade_bands SET from_percent = ?2, points = ?3 WHERE grade = ?1",
        params![grade, from, points],
    )? == 0
    {
        return Err(Error::Rule(format!(
            "There is no grade called {grade} in this scale."
        )));
    }
    Ok(())
}

/// A new grade's name: short, not one the scale has, and none that is read as something else.
fn check_name(conn: &Connection, name: &str, but: Option<&str>) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 8 || name.contains(char::is_whitespace) {
        return Err(Error::Rule(
            "Enter the grade as your university writes it, for example A* or B+.".into(),
        ));
    }
    let words = ["pass", "fail", "withdrawn"].contains(&name.to_lowercase().as_str());
    if words
        || name
            .trim_end_matches('%')
            .replace(',', ".")
            .parse::<f64>()
            .is_ok()
    {
        return Err(Error::Rule(format!(
            "\u{201c}{name}\u{201d} can't be a grade's name: Bagel reads it as a result of its own."
        )));
    }
    let there = bands(conn)?;
    if let Some(b) = there
        .iter()
        .find(|b| Some(b.grade.as_str()) != but && b.grade.eq_ignore_ascii_case(name))
    {
        return Err(Error::Rule(format!("The scale has {} already.", b.grade)));
    }
    Ok(name.to_owned())
}

/// Settings: a grade the preset scale doesn't have.
pub fn add_band(conn: &Connection, grade: &str, from: f64, points: f64) -> Result<()> {
    let grade = check_name(conn, grade, None)?;
    check_numbers(&grade, from, points)?;
    conn.execute(
        "INSERT INTO grade_bands (grade, from_percent, points) VALUES (?1, ?2, ?3)",
        params![grade, from, points],
    )?;
    Ok(())
}

/// Settings: a grade under another name, also where it is a course's final grade.
pub fn rename_band(conn: &Connection, old: &str, new: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let band = (bands(&tx)?.into_iter().find(|b| b.grade == old))
        .ok_or_else(|| Error::Rule(format!("There is no grade called {old} in this scale.")))?;
    let new = check_name(&tx, new, Some(old))?;
    if new == old {
        return Ok(());
    }
    // a band syncs by its name, so another name is another row
    tx.execute("DELETE FROM grade_bands WHERE grade = ?1", [old])?;
    add_band(&tx, &new, band.from, band.points)?;
    tx.execute(
        "UPDATE courses SET grade = ?2 WHERE grade = ?1",
        [old, &new],
    )?;
    Ok(tx.commit()?)
}

/// Settings: a grade the university doesn't give. Courses keep it as their final grade, but it
/// is in no average then; `grades::scale_change` says which those are.
pub fn remove_band(conn: &Connection, grade: &str) -> Result<()> {
    if bands(conn)?.len() <= 2 {
        return Err(Error::Rule(
            "A scale needs at least two grades. Add another one first.".into(),
        ));
    }
    conn.execute("DELETE FROM grade_bands WHERE grade = ?1", [grade])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::{self, CourseInput, TermInput};
    use crate::grades::{Scale, scale_change};

    #[test]
    fn grades_are_added_renamed_and_removed() {
        let c = crate::db::open_in_memory().unwrap();
        let term = TermInput {
            year: "Year 1".into(),
            name: "Term 1".into(),
            ..Default::default()
        };
        let term = crate::study::first_run(&c, Scale::Four, &[term]).unwrap()[0];
        let input = CourseInput {
            code: "AA100".into(),
            name: "N".into(),
            credits: 3.0,
            ..Default::default()
        };
        let id = courses::add_course(&c, term, &input).unwrap();
        let refused = courses::set_final_grade(&c, id, Some("A*"));
        assert!(refused.is_err());
        add_band(&c, " A* ", 97.0, 4.3).unwrap();
        for bad in ["a*", "", "Pass", "78", "very good"] {
            assert!(add_band(&c, bad, 50.0, 1.0).is_err(), "{bad}");
        }
        assert!(add_band(&c, "Z", 101.0, 1.0).is_err());
        courses::set_final_grade(&c, id, Some("4.3")).unwrap();
        let gpa = || {
            let list = courses::courses(&c, term).unwrap();
            crate::study::gpa(&c, &list).unwrap().map(|(_, g)| g.value)
        };
        assert_eq!(gpa(), Some(4.3));

        rename_band(&c, "A*", "A+").unwrap();
        assert!(rename_band(&c, "A+", "B").is_err());
        rename_band(&c, "A+", "a+").unwrap();
        rename_band(&c, "a+", "A+").unwrap();
        assert_eq!(
            courses::course(&c, id).unwrap().grade.as_deref(),
            Some("A+")
        );
        assert_eq!(gpa(), Some(4.3));

        // undoing another grading system brings the edited bands back
        let edited = bands(&c).unwrap();
        crate::study::set_scale(&c, Scale::Wam).unwrap();
        crate::study::put_back_scale(&c, Scale::Four, &edited).unwrap();
        assert_eq!((gpa(), bands(&c).unwrap()), (Some(4.3), edited));

        let without: Vec<_> = (bands(&c).unwrap().into_iter())
            .filter(|b| b.grade != "A+")
            .collect();
        assert_eq!(scale_change(&c, &without).unwrap()[0].code, "AA100");
        remove_band(&c, "A+").unwrap();
        assert_eq!((gpa(), bands(&c).unwrap().len()), (None, without.len()));
        for b in &without[2..] {
            remove_band(&c, &b.grade).unwrap();
        }
        assert!(remove_band(&c, &without[0].grade).is_err());
    }
}
