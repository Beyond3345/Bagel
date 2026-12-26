//! Turning a University folder into the import's questions.

use std::path::Path;

use bagel_core::Error;
use bagel_core::courses::{self, PROJECT_KINDS};
use bagel_core::files::adopt;
use bagel_core::rusqlite::Connection;
use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Window};

use super::{CourseQ, ImportFolder, OtherQ, Place, TermQ};
use crate::shell::db;

impl ImportFolder {
    /// Reads the folder and makes one question per term, course folder and other folder.
    pub(super) fn read(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bagel_core::Result<()> {
        let root = self
            .root
            .clone()
            .ok_or_else(|| Error::Rule("Choose the folder first.".into()))?;
        let scan = adopt::scan(&root);
        if scan.terms.is_empty() {
            return Err(Error::Rule(
                "No term folders here. Bagel looks for folders named like Y1T1 or Y2T1 (year, then term).".into(),
            ));
        }
        let conn = db(cx);
        let known_terms = courses::terms(&conn)?;
        let folders: Vec<(i64, Option<String>)> = {
            let mut st = conn.prepare("SELECT id, folder FROM terms")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<bagel_core::rusqlite::Result<_>>()?
        };
        let per_year = scan.terms.iter().map(|t| t.term).max().unwrap_or(2);
        let word = match per_year {
            1 | 2 => "Semester",
            3 => "Trimester",
            _ => "Term",
        };
        let input = |v: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(v))
        };
        self.forget();
        let projects = courses::projects(&conn)?;
        let other = |name: &str, place: Place, others: &mut Vec<OtherQ>| {
            let answer = projects
                .iter()
                .find(|p| p.name.to_lowercase() == name.to_lowercase())
                .and_then(|p| PROJECT_KINDS.iter().position(|k| *k == p.kind))
                .map_or(0, |k| k + 2);
            match others.iter_mut().find(|o| o.name == name) {
                Some(o) => o.places.push(place),
                None => others.push(OtherQ {
                    name: name.to_owned(),
                    places: vec![place],
                    answer,
                }),
            }
        };
        for (ti, mut ft) in scan.terms.into_iter().enumerate() {
            let known = folders
                .iter()
                .find(|(_, f)| f.as_deref() == Some(ft.folder.as_str()))
                .and_then(|(id, _)| known_terms.iter().find(|t| t.id == *id));
            let (year, name) = known.map_or_else(
                || (format!("Year {}", ft.year), format!("{word} {}", ft.term)),
                |t| (t.year.clone(), t.name.clone()),
            );
            // the term the import will use, so a course already in it can be compared
            let term = known.or_else(|| {
                known_terms
                    .iter()
                    .find(|t| t.year == year && t.name == name)
            });
            read_again(&root, &mut ft, term);
            let have = term.map_or(Ok(Vec::new()), |t| courses::courses(&conn, t.id))?;
            for f in &ft.inside {
                let path = format!("{}/{}", ft.folder, f.folder);
                let dir = root.join(&ft.folder).join(&f.folder);
                if let Some(why) = f.file.as_ref().and_then(|f| f.unreadable.as_ref()) {
                    self.unread
                        .push(format!("{path}/{}: {why}.", adopt::COURSE_FILE));
                }
                let Some(code) = &f.code else {
                    // "Course" makes its name the code
                    let code = courses::normalise_code(&f.folder);
                    let course = have.iter().find(|c| c.code == code);
                    let place = Place {
                        term: Some(ti),
                        path,
                        notes: notes(&conn, course.map(|c| c.id), &dir, f.file.as_ref())?,
                        file: f.file.clone(),
                    };
                    other(&f.folder, place, &mut self.others);
                    continue;
                };
                let file = f.file.as_ref();
                let course = have.iter().find(|c| c.code == *code);
                let name = course
                    .map(|c| c.name.clone())
                    .or_else(|| file?.name.clone())
                    .unwrap_or_default();
                let credits = course
                    .map(|c| c.credits)
                    .or_else(|| file?.credits)
                    .unwrap_or(3.0);
                self.courses.push(CourseQ {
                    term: ti,
                    folder: f.folder.clone(),
                    add: true,
                    code: input(code.clone(), window, cx),
                    name: cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Course name (optional)")
                            .default_value(name)
                    }),
                    credits: input(credits.to_string(), window, cx),
                    notes: notes(&conn, course.map(|c| c.id), &dir, file)?,
                });
            }
            self.terms.push(TermQ {
                known: known.map(|t| format!("{} · {}", t.year, t.name)),
                year: input(year, window, cx),
                name: input(name, window, cx),
                found: ft,
            });
        }
        for name in scan.others {
            let place = Place {
                term: None,
                path: name.clone(),
                file: None,
                notes: Vec::new(),
            };
            other(&name, place, &mut self.others);
        }
        Ok(())
    }
}

/// Dates without a year are read by the dates of the term Bagel has, as the import does.
fn read_again(root: &Path, ft: &mut adopt::FoundTerm, term: Option<&courses::Term>) {
    let Some(year) = term.and_then(courses::Term::without_year) else {
        return;
    };
    for f in ft.inside.iter_mut().filter(|f| f.file.is_some()) {
        f.file = adopt::read_course_file(&root.join(&ft.folder).join(&f.folder), year);
    }
}

/// What a folder's bagel-course.txt adds, and the lines in it that can't be read.
fn notes(
    conn: &Connection,
    course: Option<i64>,
    dir: &Path,
    file: Option<&adopt::CourseFile>,
) -> bagel_core::Result<Vec<String>> {
    let Some(file) = file else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    if file.unreadable.is_none() {
        out.push(preview(conn, course, dir, file)?);
    }
    if !file.problems.is_empty() {
        out.push(format!("Can't read: {}", file.problems.join(" · ")));
    }
    Ok(out)
}

/// "3 assessments in bagel-course.txt: Quiz 1 (10%, 2025-10-01, 8/10), …"; for a course already in
/// Bagel, only what is new.
fn preview(
    conn: &Connection,
    course: Option<i64>,
    dir: &Path,
    file: &adopt::CourseFile,
) -> bagel_core::Result<String> {
    let name = adopt::COURSE_FILE;
    if let Some(id) = course {
        let news = adopt::look(conn, id, dir, file)?.news;
        return Ok(if news.is_empty() {
            format!("Already in Bagel. Nothing new in {name}.")
        } else {
            format!("Already in Bagel. New in {name}: {}", news.join(", "))
        });
    }
    let rows: Vec<String> = file.rows.iter().map(ToString::to_string).collect();
    let mut out = vec![match rows.len() {
        0 => format!("No assessments in {name}."),
        1 => format!("1 assessment in {name}: {}.", rows[0]),
        n => format!("{n} assessments in {name}: {}.", rows.join(", ")),
    }];
    out.extend(file.target.iter().map(|t| format!("Target: {t}.")));
    out.extend(file.grade.iter().map(|g| format!("Final grade: {g}.")));
    Ok(out.join(" "))
}
