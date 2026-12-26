//! Turning a University folder into the import's questions.

use std::path::{Path, PathBuf};

use bagel_core::Error;
use bagel_core::courses::{self, PROJECT_KINDS};
use bagel_core::dates::Year;
use bagel_core::files::adopt;
use bagel_core::grades::Band;
use bagel_core::rusqlite::Connection;
use bagel_core::study;
use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Window};

use super::{CourseQ, GradingQ, ImportFolder, OtherQ, Place, Source, TermQ};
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
        self.forget();
        let conn = db(cx);
        let setup = scan.setup.clone().unwrap_or_default();
        self.grading = grading_question(&conn, setup.grading.clone())?;
        self.setup_problems = setup_problems(&setup, &scan);
        let known_terms = courses::terms(&conn)?;
        let folders: Vec<(i64, Option<String>)> = {
            let mut st = conn.prepare("SELECT id, folder FROM terms")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<bagel_core::rusqlite::Result<_>>()?
        };
        let per_year = scan.terms.iter().map(|t| t.term).max().unwrap_or(2);
        let input = |v: String, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(v))
        };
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
            let from_file = setup.term(&ft.folder).cloned().unwrap_or_default();
            let (year, name) = term_names(known, &from_file, per_year, &ft);
            // the term the import will use, so a course already in it can be compared
            let term = known.or_else(|| {
                known_terms
                    .iter()
                    .find(|t| t.year == year && t.name == name)
            });
            read_again(&root, &mut ft, term, from_file.dates);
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
                        source: Some(Source::new(course, dir, f.file.clone())),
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
                    source: Source::new(course, dir, f.file.clone()),
                });
            }
            let dates_text = dates_text(&conn, term, &ft.folder, from_file.dates)?;
            self.terms.push(TermQ {
                dates_text,
                known: known.map(|t| format!("{} · {}", t.year, t.name)),
                year: input(year, window, cx),
                name: input(name, window, cx),
                dates: from_file.dates,
                found: ft,
            });
        }
        for name in scan.others {
            let place = Place {
                term: None,
                path: name.clone(),
                source: None,
            };
            other(&name, place, &mut self.others);
        }
        drop(conn);
        self.read_notes(cx)
    }

    /// What each course file adds, with the grading system chosen on the Terms step.
    pub(super) fn read_notes(&mut self, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        let grading = (self.grading.as_ref())
            .filter(|g| g.take)
            .map(|g| g.file.clone());
        let places = self.others.iter_mut().flat_map(|o| &mut o.places);
        let sources = (self.courses.iter_mut().map(|c| &mut c.source))
            .chain(places.filter_map(|p| p.source.as_mut()));
        for s in sources {
            s.notes = notes(&conn, s, grading.as_ref())?;
        }
        Ok(())
    }
}

impl Source {
    fn new(
        course: Option<&courses::Course>,
        dir: PathBuf,
        file: Option<adopt::CourseFile>,
    ) -> Self {
        Self {
            course: course.map(|c| c.id),
            dir,
            file,
            notes: Vec::new(),
        }
    }
}

/// The lines of bagel-setup.txt that can't be used, a term without a folder included.
fn setup_problems(setup: &adopt::SetupFile, scan: &adopt::Scan) -> Vec<String> {
    let mut out = setup.problems.clone();
    for t in &setup.terms {
        if !scan.terms.iter().any(|f| (f.year, f.term) == t.term) {
            out.push(format!(
                "Y{}T{}: there is no such term folder",
                t.term.0, t.term.1
            ));
        }
    }
    out
}

/// The dates a term will have, then which of the file's are kept out and why.
fn dates_text(
    conn: &Connection,
    term: Option<&courses::Term>,
    folder: &str,
    dates: adopt::TermDates,
) -> bagel_core::Result<Vec<String>> {
    if dates == adopt::TermDates::default() {
        return Ok(Vec::new());
    }
    let (will, problems) = adopt::look_dates(conn, term.map(|t| t.id), folder, dates)?;
    Ok(super::steps::dates_line(&will)
        .into_iter()
        .chain(problems)
        .collect())
}

/// What a term is called: as in Bagel, else as in bagel-setup.txt, else after its folder.
fn term_names(
    known: Option<&courses::Term>,
    file: &adopt::SetupTerm,
    per_year: u32,
    ft: &adopt::FoundTerm,
) -> (String, String) {
    if let Some(t) = known {
        return (t.year.clone(), t.name.clone());
    }
    let word = match per_year {
        1 | 2 => "Semester",
        3 => "Trimester",
        _ => "Term",
    };
    let (year, name) = (file.year.clone(), file.name.clone());
    (
        year.unwrap_or_else(|| format!("Year {}", ft.year)),
        name.unwrap_or_else(|| format!("{word} {}", ft.term)),
    )
}

/// Asked when the folder's grading system or bands aren't the ones Bagel has.
fn grading_question(
    conn: &Connection,
    file: Option<adopt::Grading>,
) -> bagel_core::Result<Option<GradingQ>> {
    let Some(file) = file else { return Ok(None) };
    if !adopt::grading_differs(conn, &file)? {
        return Ok(None);
    }
    // with final grades entered, another system can change what they count for
    let graded = finals(conn)?;
    let now = study::scale(conn)?;
    let bands = if now == Some(file.scale) {
        band_changes(&study::bands(conn)?, &file.bands)
    } else {
        Vec::new()
    };
    Ok(Some(GradingQ {
        now: now.map(|s| s.name().to_owned()),
        bands,
        graded,
        take: graded == 0,
        file,
    }))
}

/// "A+ from 92% and 4.3 points (now 90% and 4.3)".
fn band_changes(now: &[Band], new: &[Band]) -> Vec<String> {
    #[allow(clippy::float_cmp)] // as typed, not worked out
    let same = |a: &Band, b: &Band| a.from == b.from && a.points == b.points;
    new.iter()
        .filter_map(|b| {
            let old = now.iter().find(|o| o.grade == b.grade)?;
            (!same(old, b)).then(|| {
                format!(
                    "{} from {}% and {} points (now {}% and {})",
                    b.grade, b.from, b.points, old.from, old.points
                )
            })
        })
        .collect()
}

/// How many courses have a final grade.
fn finals(conn: &Connection) -> bagel_core::Result<usize> {
    let mut n = 0;
    for t in courses::terms(conn)? {
        n += (courses::courses(conn, t.id)?.iter())
            .filter(|c| c.grade.is_some())
            .count();
    }
    Ok(n)
}

/// Dates without a year are read by the dates of the term Bagel has, as the import does.
fn read_again(
    root: &Path,
    ft: &mut adopt::FoundTerm,
    term: Option<&courses::Term>,
    dates: adopt::TermDates,
) {
    let from_file = || {
        let from = dates.starts.or(dates.ends)?;
        Some(Year::Around(from, dates.ends.unwrap_or(from)))
    };
    let Some(year) = term
        .and_then(courses::Term::without_year)
        .or_else(from_file)
    else {
        return;
    };
    for f in ft.inside.iter_mut().filter(|f| f.file.is_some()) {
        f.file = adopt::read_course_file(&root.join(&ft.folder).join(&f.folder), year);
    }
}

/// What a folder's bagel-course.txt adds, and the lines in it that can't be read.
fn notes(
    conn: &Connection,
    s: &Source,
    grading: Option<&adopt::Grading>,
) -> bagel_core::Result<Vec<String>> {
    let Some(file) = &s.file else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    if file.unreadable.is_none() {
        out.push(preview(conn, s, file, grading)?);
    }
    let mut problems = file.problems.clone();
    let places = file.places.iter().map(|(tag, f)| (*tag, f));
    let files =
        (file.rows.iter()).flat_map(|r| r.files.iter().map(|f| (r.assessment.title.as_str(), f)));
    for (what, f) in places.chain(files) {
        if let Err(why) = adopt::listed(&s.dir, f) {
            problems.push(format!("{what}: {why}"));
        }
    }
    if !problems.is_empty() {
        out.push(format!("Can't use: {}", problems.join(" · ")));
    }
    Ok(out)
}

/// "3 assessments in bagel-course.txt: Quiz 1 (10%, 2025-10-01, 8/10), …"; for a course already in
/// Bagel, only what is new.
fn preview(
    conn: &Connection,
    s: &Source,
    file: &adopt::CourseFile,
    grading: Option<&adopt::Grading>,
) -> bagel_core::Result<String> {
    let name = adopt::COURSE_FILE;
    if let Some(id) = s.course {
        let news = adopt::look(conn, id, &s.dir, file, grading)?.news;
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
    let look = adopt::look_words(file.icon.as_deref(), file.hue.as_deref());
    out.extend((!look.is_empty()).then(|| format!("Look: {look}.")));
    let there = (file.places.iter()).filter(|(_, f)| adopt::listed(&s.dir, f).is_ok());
    out.extend(there.map(|(tag, f)| format!("{f} as {tag}.")));
    Ok(out.join(" "))
}
