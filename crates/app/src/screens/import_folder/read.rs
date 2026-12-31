//! Turning a University folder into the import's questions.

use std::path::Path;

use bagel_core::courses::{self, PROJECT_KINDS};
use bagel_core::dates::Year;
use bagel_core::files::{self, adopt};
use bagel_core::grades::Band;
use bagel_core::rusqlite::Connection;
use bagel_core::study;
use bagel_core::{Error, grades};
use gpui_kit::component::input::InputState;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};

use super::{CourseQ, GradingQ, ImportFolder, OtherQ, Place, TermQ};
use crate::shell::db;

impl ImportFolder {
    /// Makes one question per term, course folder and other folder that was found.
    pub(super) fn read(
        &mut self,
        root: &Path,
        scan: adopt::Scan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bagel_core::Result<()> {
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
        self.stands = adopt::root_is(&conn, root)?;
        self.home = files::root(&conn)?;
        // organising goes on where it is; another folder doesn't take over unasked
        self.organise = self.home.is_some() && self.stands != adopt::Root::Other;
        let terms = courses::terms(&conn)?;
        let word = term_word(&terms, &scan);
        self.have = (terms.into_iter()).map(|t| (t.year, t.name)).collect();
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
        for (ti, ft) in scan.terms.into_iter().enumerate() {
            let file = setup.term(&ft.folder).cloned().unwrap_or_default();
            let named = file.year.is_some() || file.name.is_some();
            let known = adopt::known_term(&conn, root, &ft, named)?;
            for f in &ft.inside {
                let path = format!("{}/{}", ft.folder, f.folder);
                if let Some(Err(why)) = &f.file {
                    self.unread
                        .push(format!("{path}/{}: {why}.", adopt::COURSE_FILE));
                }
                let q = course_question(ti, f, window, cx);
                if f.code.is_some() {
                    self.courses.push(q);
                } else {
                    let place = Place {
                        term: Some(ti),
                        path,
                        course: Some(q),
                    };
                    other(&f.folder, place, &mut self.others);
                }
            }
            let year = file.year.unwrap_or_else(|| format!("Year {}", ft.year));
            let name = file.name.unwrap_or_else(|| format!("{word} {}", ft.term));
            self.terms.push(TermQ {
                known,
                other: false,
                year: input(year, window, cx),
                name: input(name, window, cx),
                dates: file.dates,
                dates_text: Vec::new(),
                found: ft,
            });
        }
        for name in scan.others {
            let place = Place {
                term: None,
                path: name.clone(),
                course: None,
            };
            other(&name, place, &mut self.others);
        }
        drop(conn);
        self.look(0, cx)
    }

    /// The answers so far. One of a step after `step` may still be wrong: a default stands in for it.
    pub(super) fn plan(&self, step: usize, cx: &App) -> bagel_core::Result<adopt::Plan> {
        let value = |i: &Entity<InputState>| i.read(cx).value().trim().to_owned();
        let root = self
            .root
            .clone()
            .ok_or_else(|| Error::Rule("Choose the folder first.".into()))?;
        let mut terms: Vec<adopt::PlanTerm> = self
            .terms
            .iter()
            .map(|t| adopt::PlanTerm {
                folder: t.found.folder.clone(),
                term: match &t.known {
                    Some(k) if !t.other => adopt::Which::Is(k.id),
                    _ => adopt::Which::Named,
                },
                year: value(&t.year),
                name: value(&t.name),
                dates: t.dates,
                courses: Vec::new(),
            })
            .collect();
        let course = |c: &CourseQ, sure: bool| {
            let code = Some(value(&c.code))
                .filter(|v| !v.is_empty() || sure)
                .unwrap_or_else(|| c.folder.clone());
            let name = Some(value(&c.name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| code.clone());
            // not asked for a course Bagel has
            let credits = match grades::parse_credits(&value(&c.credits)) {
                Ok(n) => n,
                Err(_) if !sure || c.known.is_some() => 3.0,
                Err(_) => {
                    return Err(Error::Rule(format!(
                        "Give {} its credits as a number above 0, for example 3 or 7.5.",
                        c.folder
                    )));
                }
            };
            Ok(adopt::PlanCourse {
                folder: c.folder.clone(),
                code,
                name,
                credits,
                file: c.file.clone(),
            })
        };
        for c in self.courses.iter().filter(|c| c.add) {
            terms[c.term].courses.push(course(c, step >= 2)?);
        }
        let mut projects = Vec::new();
        for o in &self.others {
            match o.answer {
                0 => {}
                1 => {
                    for c in o.places.iter().filter_map(|p| p.course.as_ref()) {
                        terms[c.term].courses.push(course(c, step >= 3)?);
                    }
                }
                k => projects.push(adopt::PlanProject {
                    kind: PROJECT_KINDS[k - 2].into(),
                    name: o.name.clone(),
                    folders: o.places.iter().map(|p| p.path.clone()).collect(),
                }),
            }
        }
        terms.retain(|t| {
            !t.courses.is_empty() || self.organise || t.dates != adopt::TermDates::default()
        });
        let mut subfolders = files::subfolders(&db(cx))?;
        subfolders.truncate([usize::MAX, 2, 0][self.subs]);
        Ok(adopt::Plan {
            root,
            organise: self.organise,
            subfolders,
            grading: (self.grading.as_ref())
                .filter(|g| g.take)
                .map(|g| g.file.clone()),
            terms,
            projects,
        })
    }

    /// Tries the import with the answers of the steps up to `step`, and notes what each term and
    /// course gets.
    pub(super) fn look(&mut self, step: usize, cx: &App) -> bagel_core::Result<()> {
        let plan = self.plan(step, cx)?;
        let (added, seen) = adopt::preview(&db(cx), &plan)?;
        self.shown = added;
        let term =
            |i: usize, terms: &[TermQ]| (seen.iter()).find(|s| s.folder == terms[i].found.folder);
        for i in 0..self.terms.len() {
            let text = term(i, &self.terms)
                .filter(|_| self.terms[i].dates != adopt::TermDates::default())
                .map(|s| {
                    let line = super::steps::dates_line(&s.dates).into_iter();
                    line.chain(s.problems.iter().cloned()).collect()
                });
            self.terms[i].dates_text = text.unwrap_or_default();
        }
        let places = self.others.iter_mut().flat_map(|o| &mut o.places);
        let all = (self.courses.iter_mut()).chain(places.filter_map(|p| p.course.as_mut()));
        for q in all {
            let seen = term(q.term, &self.terms)
                .and_then(|t| t.courses.iter().find(|c| c.folder == q.folder));
            q.known = seen.and_then(|s| s.known.clone());
            q.notes = seen.map_or_else(Vec::new, |s| notes(s, q.file.as_ref()));
        }
        Ok(())
    }

    /// After an answer that changes what is shown on the same step.
    pub(super) fn look_again(&mut self, cx: &mut Context<Self>) {
        // the steps before this one are right, this one may not be finished
        self.problem = self
            .look(self.step.saturating_sub(1), cx)
            .err()
            .map(Into::into);
        cx.notify();
    }
}

fn input(v: String, window: &mut Window, cx: &mut Context<ImportFolder>) -> Entity<InputState> {
    cx.new(|cx| InputState::new(window, cx).default_value(v))
}

/// The fields of a folder that is a course or can be answered as one, as its file says.
fn course_question(
    term: usize,
    f: &adopt::Found,
    window: &mut Window,
    cx: &mut Context<ImportFolder>,
) -> CourseQ {
    let file = f.file.as_ref();
    let file = file.map(|t| adopt::course_file(t, Year::nearest()));
    let (name, credits) = file.map_or((None, None), |f| (f.name, f.credits));
    // "Course" makes a folder's name the code
    let code = (f.code.clone()).unwrap_or_else(|| courses::normalise_code(&f.folder));
    CourseQ {
        term,
        folder: f.folder.clone(),
        add: true,
        code: input(code, window, cx),
        name: cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Course name (optional)")
                .default_value(name.unwrap_or_default())
        }),
        credits: input(credits.unwrap_or(3.0).to_string(), window, cx),
        file: f.file.clone(),
        known: None,
        notes: Vec::new(),
    }
}

/// What a term is called when the folder doesn't say: as the ones in Bagel (`Semester 1`), else by
/// how many a year has.
fn term_word(have: &[courses::Term], scan: &adopt::Scan) -> String {
    let own = have.iter().find_map(|t| {
        let (word, n) = t.name.trim().rsplit_once(' ')?;
        (n.parse::<u8>().is_ok() && word.chars().all(char::is_alphabetic)).then(|| word.to_owned())
    });
    own.unwrap_or_else(|| {
        let word = match scan.terms.iter().map(|t| t.term).max() {
            None | Some(1 | 2) => "Semester",
            Some(3) => "Trimester",
            _ => "Term",
        };
        word.to_owned()
    })
}

/// "New in bagel-course.txt: Quiz 1 (10%, 2025-10-01, 8/10), target 80%", then what can't be used.
fn notes(s: &adopt::CourseSeen, file: Option<&adopt::FileText>) -> Vec<String> {
    let name = adopt::COURSE_FILE;
    let news = s.news.join(", ");
    let had = if s.known.is_some() {
        "Already in Bagel. "
    } else {
        ""
    };
    let mut out = Vec::new();
    match file {
        Some(Ok(_)) if news.is_empty() => out.push(format!("{had}Nothing new in {name}.")),
        Some(Ok(_)) => out.push(format!("{had}New in {name}: {news}.")),
        // one that can't be read is named above the list
        Some(Err(_)) | None if had.is_empty() => {}
        Some(Err(_)) | None => out.push(had.trim_end().to_owned()),
    }
    if !s.problems.is_empty() && !matches!(file, Some(Err(_))) {
        out.push(format!("Can't use: {}", s.problems.join(" · ")));
    }
    out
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
        band_changes(&study::bands(conn)?, &file.bands, "now")
    } else {
        band_changes(&file.scale.preset_bands(), &file.bands, "usually")
    };
    let changed = bagel_core::grades::scale_change(conn, &file.bands)?;
    Ok(Some(GradingQ {
        now: now.map(|s| s.name().to_owned()),
        bands,
        changes: crate::screens::settings::grade_changes(&changed),
        take: graded == 0,
        file,
    }))
}

/// "A+ from 92% and 4.3 points (now 90% and 4.3)".
fn band_changes(now: &[Band], new: &[Band], when: &str) -> Vec<String> {
    #[allow(clippy::float_cmp)] // as typed, not worked out
    let same = |a: &Band, b: &Band| a.from == b.from && a.points == b.points;
    new.iter()
        .filter_map(|b| {
            let old = now.iter().find(|o| o.grade == b.grade)?;
            (!same(old, b)).then(|| {
                format!(
                    "{} from {}% and {} points ({when} {}% and {})",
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
