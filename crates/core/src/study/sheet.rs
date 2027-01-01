//! Every course with its credits and results as a table for a spreadsheet.

use std::fmt::Write as _;

use rusqlite::Connection;

use super::{bands, cumulative, scale};
use crate::courses::{self, Course};
use crate::grades::{self, GpaCourse, Scale, points};
use crate::{Error, Result};

/// The courses by term, then the totals the Courses page shows, as CSV. It starts with a UTF-8
/// mark: without one Excel garbles a Chinese name.
pub fn spreadsheet(conn: &Connection) -> Result<String> {
    let scale = scale(conn)?;
    let bands = bands(conn)?;
    let wam = scale == Some(Scale::Wam);
    let mut out = String::from("\u{feff}");
    let head = "Year,Term,Code,Name,Credits,Final grade,Mark so far %";
    line(&mut out, head.split(',').chain((!wam).then_some("Points")));
    let mut all: Vec<Course> = Vec::new();
    for t in courses::terms(conn)? {
        for c in courses::courses(conn, t.id)? {
            let so_far = courses::standing(conn, c.id)?.so_far;
            let worth = GpaCourse {
                credits: c.credits,
                final_grade: c.grade.as_deref(),
                projected: None,
            }
            .worth(scale.unwrap_or(Scale::Four), &bands);
            let cells = [
                words(&t.year),
                words(&t.name),
                words(&c.code),
                words(&c.name),
                c.credits.to_string(),
                c.grade.clone().unwrap_or_default(),
                so_far.map_or_default(|p| format!("{p:.1}")),
            ];
            let last = (!wam).then(|| worth.map_or_default(points));
            line(&mut out, cells.into_iter().chain(last));
            all.push(c);
        }
    }
    if all.is_empty() {
        return Err(Error::Rule("There are no courses to save yet.".into()));
    }
    let (credits, earned) = grades::credits(conn, &all)?;
    let word = if earned { "earned" } else { "taken" };
    out.push_str("\r\n");
    line(&mut out, [format!("Credits {word}"), credits.to_string()]);
    if let Some((s, g)) = cumulative(conn, &all)? {
        let with = if g.projected {
            ", with marks so far"
        } else {
            ""
        };
        let name = format!("Cumulative {}{with}", s.word());
        line(&mut out, [name, format!("{:.2}", g.value)]);
    }
    Ok(out)
}

/// A name as text: one that starts like a formula would be run as one.
fn words(name: &str) -> String {
    if name.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{name}")
    } else {
        name.to_owned()
    }
}

fn line(out: &mut String, cells: impl IntoIterator<Item = impl AsRef<str>>) {
    for (i, cell) in cells.into_iter().enumerate() {
        let cell = cell.as_ref();
        let comma = if i == 0 { "" } else { "," };
        let _ = if cell.contains([',', '"', '\n', '\r']) {
            write!(out, "{comma}\"{}\"", cell.replace('"', "\"\""))
        } else {
            write!(out, "{comma}{cell}")
        };
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::courses::CourseInput;

    #[test]
    fn a_name_is_never_a_formula() {
        assert_eq!(words("=1+2"), "'=1+2");
        assert_eq!(words("Maths -1"), "Maths -1");
    }

    #[test]
    fn courses_and_totals_as_a_table() {
        let c = crate::db::open_in_memory().unwrap();
        c.execute_batch("INSERT INTO study (scale) VALUES ('4.0')")
            .unwrap();
        crate::study::set_bands(&c, &Scale::Four.preset_bands()).unwrap();
        let term = courses::add_term(&c, "Year 1", "Semester 1", None, None).unwrap();
        assert!(spreadsheet(&c).is_err());
        let input = CourseInput {
            code: "CIVL1000".into(),
            name: "結構, \"part\" 1".into(),
            credits: 3.0,
            target: None,
            icon: None,
            hue: None,
        };
        let id = courses::add_course(&c, term, &input).unwrap();
        courses::save_course(&c, id, &input, Some("A")).unwrap();
        let text = spreadsheet(&c).unwrap();
        let rows: Vec<&str> = text.split("\r\n").collect();
        assert!(rows[0].starts_with("\u{feff}Year,Term,Code"));
        assert_eq!(
            rows[1],
            "Year 1,Semester 1,CIVL1000,\"結構, \"\"part\"\" 1\",3,A,,4.0"
        );
        assert_eq!(&rows[3..5], ["Credits earned,3", "Cumulative GPA,4.00"]);
    }
}
