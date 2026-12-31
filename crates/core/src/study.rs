//! How the user's university counts, set on first run: the terms and the grading system with
//! its bands.

use rusqlite::{Connection, OptionalExtension, params};

use crate::courses::{self, Course, TermInput};
use crate::grades::{self, Band, Gpa, GpaCourse, Scale};
use crate::{Error, Result};

/// The grading system, or `None` before the first run.
pub fn scale(conn: &Connection) -> Result<Option<Scale>> {
    let key: Option<String> = conn
        .query_row("SELECT scale FROM study WHERE id = 1", [], |r| r.get(0))
        .optional()?;
    Ok(key.and_then(|k| Scale::from_key(&k)))
}

/// First run: stores the grading system with its starting bands, and the user's terms with
/// their dates and exam periods. Nothing is stored if any term breaks a rule. Returns every
/// term's id, in order: a later change to them goes through `run_again`.
pub fn first_run(conn: &Connection, scale: Scale, terms: &[TermInput]) -> Result<Vec<i64>> {
    // a term Bagel has already isn't added twice
    let existing = courses::terms(conn)?;
    let rows: Vec<_> = terms
        .iter()
        .map(|t| {
            let same = existing
                .iter()
                .find(|e| e.year.trim() == t.year.trim() && e.name.trim() == t.name.trim());
            (same.map(|e| e.id), t.clone())
        })
        .collect();
    run_again(conn, scale, &rows)
}

fn put_scale(conn: &Connection, scale: Scale) -> Result<()> {
    // the same system again is no change, so it doesn't win over one chosen on another computer
    conn.execute(
        "INSERT INTO study (id, scale) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET scale = excluded.scale",
        [scale.key()],
    )?;
    Ok(())
}

fn set_bands(conn: &Connection, bands: &[Band]) -> Result<()> {
    conn.execute("DELETE FROM grade_bands", [])?;
    for b in bands {
        conn.execute(
            "INSERT INTO grade_bands (grade, from_percent, points) VALUES (?1, ?2, ?3)",
            params![b.grade, b.from, b.points],
        )?;
    }
    Ok(())
}

/// The folder import: a grading system with the university's own bands, in its transaction.
pub(crate) fn use_grading(conn: &Connection, scale: Scale, bands: &[Band]) -> Result<()> {
    // a new choice of system for sync, also when it is the same one: its bands then go as a whole.
    // One by one, they would mix with those of a system chosen on another computer meanwhile
    conn.execute("DELETE FROM study", [])?;
    put_scale(conn, scale)?;
    set_bands(conn, bands)
}

/// Settings › Run setup again: a term with an id is that term, renamed or re-dated; one without
/// is new. Nothing is deleted, and the bands are only reset when the grading system changes.
/// Returns every term's id, in order.
pub fn run_again(
    conn: &Connection,
    scale: Scale,
    terms: &[(Option<i64>, TermInput)],
) -> Result<Vec<i64>> {
    if terms.is_empty() {
        return Err(Error::Rule("Add at least one term.".into()));
    }
    let tx = conn.unchecked_transaction()?;
    let same_scale = self::scale(&tx)? == Some(scale);
    put_scale(&tx, scale)?;
    if !same_scale {
        set_bands(&tx, &scale.preset_bands())?;
    }
    let existing = courses::terms(&tx)?;
    // names may move between these terms (a swap, or each taking the next one's), so every name
    // being given up is out of the way before the first is written
    for (id, t) in terms {
        tx.execute(
            "UPDATE terms SET name = 'renaming ' || id WHERE id = ?1 AND (year <> ?2 OR name <> ?3)",
            params![id, t.year.trim(), t.name.trim()],
        )?;
    }
    let mut ids = Vec::with_capacity(terms.len());
    for (id, t) in terms {
        // one removed meanwhile (on another computer) is added again
        let id = match id.filter(|id| existing.iter().any(|e| e.id == *id)) {
            Some(id) => id,
            None => courses::add_term(&tx, &t.year, &t.name, t.starts, t.ends)?,
        };
        courses::update_term(&tx, id, t)?;
        ids.push(id);
    }
    // a new year with the old one's dates: Today couldn't tell which of the two is running
    let now = courses::terms(&tx)?;
    let new = |id| ids.contains(&id) && !existing.iter().any(|e| e.id == id);
    for t in now.iter().filter(|t| new(t.id) && t.starts.is_some()) {
        let same = |o: &&courses::Term| o.id != t.id && (o.starts, o.ends) == (t.starts, t.ends);
        if let Some(o) = now.iter().find(same) {
            return Err(Error::Rule(format!(
                "{} · {} has the same dates as {} · {}. Give it its own.",
                t.year, t.name, o.year, o.name
            )));
        }
    }
    tx.commit()?;
    Ok(ids)
}

/// Settings: a new grading system. Its starting bands replace the old ones; every GPA is
/// worked out again from the marks the next time it is shown.
pub fn set_scale(conn: &Connection, scale: Scale) -> Result<()> {
    if self::scale(conn)? == Some(scale) {
        return Ok(()); // the bands stay as edited
    }
    let tx = conn.unchecked_transaction()?;
    if tx.execute("UPDATE study SET scale = ?1 WHERE id = 1", [scale.key()])? == 0 {
        return Err(Error::Rule(
            "Finish the first-run setup before changing the grading system.".into(),
        ));
    }
    set_bands(&tx, &scale.preset_bands())?;
    tx.commit()?;
    Ok(())
}

/// Undo for `set_scale`: the grading system and bands as they were.
pub fn put_back_scale(conn: &Connection, scale: Scale, bands: &[Band]) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("UPDATE study SET scale = ?1 WHERE id = 1", [scale.key()])?;
    set_bands(&tx, bands)?;
    tx.commit()?;
    Ok(())
}

/// Settings: one band edited to the university's handbook (its lowest percentage and points).
pub fn set_band(conn: &Connection, grade: &str, from: f64, points: f64) -> Result<()> {
    if !(0.0..=100.0).contains(&from) {
        return Err(Error::Rule(format!(
            "{grade}'s lowest mark must be between 0 and 100."
        )));
    }
    if !points.is_finite() || points < 0.0 {
        return Err(Error::Rule(format!("{grade}'s points must be 0 or more.")));
    }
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

/// The bands, highest first. Empty for WAM.
pub fn bands(conn: &Connection) -> Result<Vec<Band>> {
    let mut st = conn.prepare(
        "SELECT grade, from_percent, points FROM grade_bands ORDER BY from_percent DESC, points DESC, grade",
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
    let Some(scale) = scale(conn)? else {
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
    let g = if scale == Scale::Wam {
        grades::wam(&input)
    } else {
        grades::gpa(&input, &bands(conn)?)
    };
    Ok(g.map(|g| (scale, g)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn bands_take_only_possible_numbers() {
        let conn = crate::db::open_in_memory().unwrap();
        first_run(
            &conn,
            Scale::FourThree,
            &[TermInput {
                year: "Year 1".into(),
                name: "Term 1".into(),
                ..Default::default()
            }],
        )
        .unwrap();
        for (from, points) in [(101.0, 4.0), (85.0, -1.0), (85.0, f64::INFINITY)] {
            let e = set_band(&conn, "A", from, points).unwrap_err();
            assert!(matches!(e, Error::Rule(_)), "{e}");
        }
        // one that passes its neighbour is taken, and named while it is so
        assert_eq!(crate::grades::wrong_order(&bands(&conn).unwrap()), None);
        set_band(&conn, "A", 10.0, 4.0).unwrap();
        assert!(crate::grades::wrong_order(&bands(&conn).unwrap()).is_some());
    }

    #[test]
    fn first_run_stores_the_users_terms() {
        let conn = crate::db::open_in_memory().unwrap();
        assert_eq!(scale(&conn).unwrap(), None);
        let d = |m, day| NaiveDate::from_ymd_opt(2027, m, day);
        let term = |name: &str, s, e, exams| TermInput {
            year: "Year 1".into(),
            name: name.into(),
            starts: s,
            ends: e,
            exams,
        };
        let terms = [
            term("Term 1", d(1, 11), d(3, 26), None),
            term("Term 2", d(4, 12), d(6, 25), d(6, 14).zip(d(6, 25))),
            term("Term 3", d(9, 6), d(11, 26), None),
        ];
        assert!(first_run(&conn, Scale::Four, &[]).is_err());
        let mut bad = terms.clone();
        bad[2].exams = d(12, 1).zip(d(12, 5));
        assert!(first_run(&conn, Scale::Four, &bad).is_err());
        assert_eq!(scale(&conn).unwrap(), None, "nothing kept after a refusal");
        first_run(&conn, Scale::FourThree, &terms).unwrap();
        assert_eq!(scale(&conn).unwrap(), Some(Scale::FourThree));
        let got = crate::courses::terms(&conn).unwrap();
        assert_eq!(got.len(), 3);
        assert_eq!((got[0].starts, got[1].exams), (d(1, 11), terms[1].exams));
        assert_eq!(bands(&conn).unwrap()[0].grade, "A+");
        assert_eq!(gpa(&conn, &[]).unwrap(), None);
        first_run(&conn, Scale::FourThree, &terms).unwrap();
        assert_eq!(crate::courses::terms(&conn).unwrap().len(), 3);
    }

    #[test]
    fn setup_again_renames_terms_and_never_doubles_them() {
        let conn = crate::db::open_in_memory().unwrap();
        let term = |year: &str, name: &str| TermInput {
            year: year.into(),
            name: name.into(),
            ..TermInput::default()
        };
        let names = || {
            let mut n: Vec<_> = crate::courses::terms(&conn)
                .unwrap()
                .into_iter()
                .map(|t| (t.year, t.name))
                .collect();
            n.sort();
            n
        };
        let year = |y: &str, n: &[&str]| -> Vec<_> {
            n.iter().map(|n| (y.to_owned(), (*n).to_owned())).collect()
        };
        first_run(&conn, Scale::Four, &[term("Year 1", "Semester 1")]).unwrap();
        let id = crate::courses::terms(&conn).unwrap()[0].id;
        let rows = [
            (Some(id), term("Year 1", "Autumn")),
            (None, term("Year 1", "Spring")),
        ];
        let ids = run_again(&conn, Scale::Four, &rows).unwrap();
        assert_eq!((ids.len(), ids[0]), (2, id));
        assert_eq!(names(), year("Year 1", &["Autumn", "Spring"]));
        // a new term can't take over one that is there, and a refusal changes nothing
        let clash = [
            (Some(id), term("Year 1", "Fall")),
            (None, term("Year 1", "Spring")),
        ];
        assert!(run_again(&conn, Scale::Four, &clash).is_err());
        assert_eq!(names(), year("Year 1", &["Autumn", "Spring"]));

        // names move between the terms, or to a new one; each id keeps its own row
        let set = |to: [&str; 2]| {
            let rows = [
                (Some(ids[0]), term("Year 1", to[0])),
                (Some(ids[1]), term("Year 1", to[1])),
            ];
            run_again(&conn, Scale::Four, &rows)
        };
        let now = || {
            let all = crate::courses::terms(&conn).unwrap();
            [ids[0], ids[1]].map(|id| all.iter().find(|t| t.id == id).unwrap().name.clone())
        };
        for to in [
            ["Spring", "Autumn"],
            ["Autumn", "Winter"],
            ["Winter", "Summer"],
        ] {
            assert_eq!(set(to).unwrap(), ids);
            assert_eq!(now(), to);
        }
        assert!(set(["Fall", "Fall"]).is_err(), "one name twice");
        let new = crate::courses::add_term(&conn, "Year 1", "Fall", None, None).unwrap();
        assert!(set(["Summer", "Fall"]).is_err(), "a term not in the form");
        assert_eq!(now(), ["Winter", "Summer"]);
        crate::courses::remove_term(&conn, new).unwrap();
        let taken = [
            (Some(ids[0]), term("Year 1", "Fall")),
            (None, term("Year 1", "Winter")),
        ];
        run_again(&conn, Scale::Four, &taken).unwrap();
        assert_eq!(names(), year("Year 1", &["Fall", "Summer", "Winter"]));

        // a new year needs dates of its own
        let day = |m, d| chrono::NaiveDate::from_ymd_opt(2026, m, d);
        let dated = |y: &str, m| TermInput {
            starts: day(m, 1),
            ends: day(m + 3, 20),
            ..term(y, "Autumn")
        };
        let had = dated("Year 1", 9);
        run_again(&conn, Scale::Four, &[(Some(ids[0]), had)]).unwrap();
        assert!(run_again(&conn, Scale::Four, &[(None, dated("Year 2", 9))]).is_err());
        run_again(&conn, Scale::Four, &[(None, dated("Year 2", 2))]).unwrap();
    }

    #[test]
    fn names_that_move_sync_as_they_end_up() {
        use crate::sync::capture::{flush, install};
        let conn = crate::db::open_in_memory().unwrap();
        install(&conn).unwrap();
        let term = |name: &str| TermInput {
            year: "Year 1".into(),
            name: name.into(),
            ..TermInput::default()
        };
        let first = [term("Semester 1"), term("Semester 2"), term("Semester 3")];
        let ids = first_run(&conn, Scale::Four, &first).unwrap();
        flush(&conn, "aaaa", 1_000).unwrap();
        let rows = [
            (Some(ids[0]), term("Semester 2")),
            (Some(ids[1]), term("Semester 1")),
            (Some(ids[2]), term("Semester 3")),
        ];
        run_again(&conn, Scale::Four, &rows).unwrap();
        let sent: Vec<_> = flush(&conn, "aaaa", 2_000)
            .unwrap()
            .into_iter()
            .filter(|op| op.t == "terms")
            .map(|op| (op.id, serde_json::Value::from(op.set.unwrap())))
            .collect();
        assert_eq!(
            sent,
            [
                (ids[0].into(), serde_json::json!({ "name": "Semester 2" })),
                (ids[1].into(), serde_json::json!({ "name": "Semester 1" })),
            ]
        );
    }

    #[test]
    fn a_first_run_pressed_again_changes_its_own_terms() {
        let conn = crate::db::open_in_memory().unwrap();
        let term = |year: &str, name: &str| TermInput {
            year: year.into(),
            name: name.into(),
            ..TermInput::default()
        };
        let first = [term("Year 1", "Semester 1"), term("Year 1", "Semester 2")];
        let ids = first_run(&conn, Scale::Four, &first).unwrap();
        // the folder step failed; the user renames a term and the year, and presses Start again
        let rows = [
            (Some(ids[0]), term("Year 2", "Autumn")),
            (Some(ids[1]), term("Year 2", "Semester 2")),
        ];
        assert_eq!(run_again(&conn, Scale::Four, &rows).unwrap(), ids);
        let got = crate::courses::terms(&conn).unwrap();
        let got: Vec<_> = got.iter().map(|t| (&*t.year, &*t.name)).collect();
        assert_eq!(got, [("Year 2", "Autumn"), ("Year 2", "Semester 2")]);
    }

    #[test]
    fn settings_change_the_scale_and_bands() {
        let conn = crate::db::open_in_memory().unwrap();
        assert!(set_scale(&conn, Scale::Wam).is_err(), "needs setup first");
        let t = TermInput {
            year: "Year 1".into(),
            name: "Semester 1".into(),
            ..TermInput::default()
        };
        first_run(&conn, Scale::Four, &[t]).unwrap();
        set_scale(&conn, Scale::Seven).unwrap();
        assert_eq!(scale(&conn).unwrap(), Some(Scale::Seven));
        let top = bands(&conn).unwrap()[0].clone();
        set_band(&conn, &top.grade, 84.5, 7.0).unwrap();
        assert!((bands(&conn).unwrap()[0].from - 84.5).abs() < 1e-9);
        assert!(set_band(&conn, "Z", 50.0, 1.0).is_err());
        assert!(set_band(&conn, &top.grade, 101.0, 7.0).is_err());
        set_scale(&conn, Scale::Wam).unwrap();
        assert!(bands(&conn).unwrap().is_empty());
    }
}
