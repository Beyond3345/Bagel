//! "Import a folder" (owner request, 10 December 2026): reads a University folder the user
//! already keeps and walks them through it one question at a time: which folder, what each
//! `Y1T1` term is called, which course folders to add and their names, what the other folders
//! are (a society, a project, a competition, or nothing), and whether Bagel should organise the
//! folder from now on. Nothing on disk is moved or renamed.

use std::path::PathBuf;

use bagel_core::courses::{self, PROJECT_KINDS};
use bagel_core::files::{self, adopt};
use bagel_core::{Error, settings};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

mod steps;

use super::main_column;
use crate::shell::{Nav, Route, db};
use crate::ui::{self, Problem};
use steps::question;

const STEPS: [&str; 5] = ["Folder", "Terms", "Courses", "Other folders", "Organising"];
/// The answers for a folder that is not a course code.
const OTHER: [&str; 5] = ["Skip", "Course", "Project", "Society", "Competition"];

struct TermQ {
    found: adopt::FoundTerm,
    year: Entity<InputState>,
    name: Entity<InputState>,
    /// "Year 1 · Semester 1", when Bagel already has the term this folder belongs to.
    known: Option<String>,
}

struct CourseQ {
    term: usize,
    folder: String,
    add: bool,
    code: Entity<InputState>,
    name: Entity<InputState>,
    credits: Entity<InputState>,
    /// "4 assessments from bagel-course.txt", and any lines it couldn't read.
    note: Option<String>,
}

/// A folder name that isn't a course code, with every place it appears (`Kickstart` in two terms).
struct OtherQ {
    name: String,
    /// (term index or None for the top level, folder path relative to the root)
    places: Vec<(Option<usize>, String)>,
    /// Index into `OTHER`.
    answer: usize,
}

pub struct ImportFolder {
    root: Option<PathBuf>,
    step: usize,
    terms: Vec<TermQ>,
    courses: Vec<CourseQ>,
    others: Vec<OtherQ>,
    organise: bool,
    /// 0 the subfolders set in Settings, 1 Lectures and Tutorials only, 2 none.
    subs: usize,
    done: Option<adopt::Added>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for ImportFolder {}

impl ImportFolder {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        let conn = db(cx);
        let root = files::root(&conn).ok().flatten().or_else(|| {
            settings::get(&conn, settings::BASE_FOLDER)
                .ok()
                .flatten()
                .map(PathBuf::from)
        });
        Self {
            root,
            step: 0,
            terms: Vec::new(),
            courses: Vec::new(),
            others: Vec::new(),
            organise: files::organising(&conn).unwrap_or(false),
            subs: 0,
            done: None,
            problem: None,
            original: false,
        }
    }

    pub(super) fn choose(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            this.update(cx, |this, cx| {
                this.root = p.into_iter().next();
                this.terms.clear();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads the folder and makes one question per term, course folder and other folder.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bagel_core::Result<()> {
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
        self.terms.clear();
        self.courses.clear();
        self.others.clear();
        let projects = courses::projects(&conn)?;
        let other = |name: &str, place: (Option<usize>, String), others: &mut Vec<OtherQ>| {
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
            let known = folders
                .iter()
                .find(|(_, f)| f.as_deref() == Some(ft.folder.as_str()))
                .and_then(|(id, _)| known_terms.iter().find(|t| t.id == *id));
            let (year, name) = known.map_or_else(
                || (format!("Year {}", ft.year), format!("{word} {}", ft.term)),
                |t| (t.year.clone(), t.name.clone()),
            );
            for f in &ft.inside {
                let path = format!("{}/{}", ft.folder, f.folder);
                match &f.code {
                    Some(code) => {
                        let file = f.file.as_ref();
                        let name = file.and_then(|f| f.name.clone()).unwrap_or_default();
                        let credits = file.and_then(|f| f.credits).unwrap_or(3);
                        let note = file.map(|f| {
                            let n = f.rows.len();
                            let mut s = format!(
                                "{n} assessment{} from {}",
                                if n == 1 { "" } else { "s" },
                                adopt::COURSE_FILE
                            );
                            if !f.problems.is_empty() {
                                s = format!("{s} · skipped: {}", f.problems.join("; "));
                            }
                            s
                        });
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
                            note,
                        });
                    }
                    None => other(&f.folder, (Some(ti), path), &mut self.others),
                }
            }
            self.terms.push(TermQ {
                known: known.map(|t| format!("{} · {}", t.year, t.name)),
                year: input(year, window, cx),
                name: input(name, window, cx),
                found: ft,
            });
        }
        for name in scan.others {
            other(&name, (None, name.clone()), &mut self.others);
        }
        Ok(())
    }

    fn plan(&self, cx: &App) -> bagel_core::Result<adopt::Plan> {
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
                year: value(&t.year),
                name: value(&t.name),
                courses: Vec::new(),
            })
            .collect();
        for c in self.courses.iter().filter(|c| c.add) {
            let code = value(&c.code);
            let name = Some(value(&c.name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| code.clone());
            let credits = value(&c.credits)
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| {
                    Error::Rule(format!(
                        "Give {code} its credits as a whole number, for example 3."
                    ))
                })?;
            terms[c.term].courses.push(adopt::PlanCourse {
                folder: c.folder.clone(),
                code,
                name,
                credits,
            });
        }
        let mut projects = Vec::new();
        for o in &self.others {
            match o.answer {
                0 => {}
                1 => {
                    for (term, path) in &o.places {
                        let Some(term) = term else {
                            return Err(Error::Rule(format!(
                                "{} is not inside a term folder, so it can't be a course. Make it a project, or skip it.",
                                o.name
                            )));
                        };
                        terms[*term].courses.push(adopt::PlanCourse {
                            folder: path.rsplit('/').next().unwrap_or(path).to_owned(),
                            code: o.name.clone(),
                            name: o.name.clone(),
                            credits: 3,
                        });
                    }
                }
                k => projects.push(adopt::PlanProject {
                    kind: PROJECT_KINDS[k - 2].into(),
                    name: o.name.clone(),
                    folders: o.places.iter().map(|(_, p)| p.clone()).collect(),
                }),
            }
        }
        terms.retain(|t| !t.courses.is_empty() || self.organise);
        let subfolders = match self.subs {
            0 => files::subfolders(&db(cx))?,
            1 => files::ENGLISH[..2]
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            _ => Vec::new(),
        };
        Ok(adopt::Plan {
            root,
            organise: self.organise,
            subfolders,
            terms,
            projects,
        })
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let r = match self.step {
            0 if self.terms.is_empty() => self.read(window, cx),
            1 => self.terms.iter().try_for_each(|t| {
                let (y, n) = (t.year.read(cx).value(), t.name.read(cx).value());
                if y.trim().is_empty() || n.trim().is_empty() {
                    Err(Error::Rule(format!(
                        "Name the year and term for {}.",
                        t.found.folder
                    )))
                } else {
                    Ok(())
                }
            }),
            4 => self.import(cx),
            _ => Ok(()),
        };
        match r {
            Ok(()) if self.step < 4 => self.step += 1,
            Ok(()) => {}
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn import(&mut self, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let plan = self.plan(cx)?;
        let added = adopt::import(&db(cx), &plan)?;
        self.done = Some(added);
        cx.emit(Nav::Changed);
        Ok(())
    }
}

impl Render for ImportFolder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.step > 0 || self.done.is_some() {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let toggle = {
            let me = cx.entity();
            move |_: &mut Window, cx: &mut App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        if let Some(a) = &self.done {
            let line = format!(
                "Added {} term{}, {} course{} and {} project{}{}.",
                a.terms,
                if a.terms == 1 { "" } else { "s" },
                a.courses,
                if a.courses == 1 { "" } else { "s" },
                a.projects,
                if a.projects == 1 { "" } else { "s" },
                if a.matched > 0 {
                    format!("; {} already in Bagel got their folders", a.matched)
                } else {
                    String::new()
                }
            );
            let from_files = (a.assessments > 0).then(|| {
                format!(
                    "{} assessments came from {} files.",
                    a.assessments,
                    adopt::COURSE_FILE
                )
            });
            let skipped =
                (!a.problems.is_empty()).then(|| format!("Skipped: {}", a.problems.join(" · ")));
            return main_column()
                .child(super::heading("Import a folder", "", &t))
                .child(
                    ui::panel(&t)
                        .p(px(16.))
                        .gap(px(10.))
                        .child(question("Done", &t))
                        .child(ui::muted(line, &t))
                        .when_some(from_files, |c, l| c.child(ui::muted(l, &t)))
                        .when_some(skipped, |c, l| c.child(ui::muted(l, &t)))
                        .child(ui::muted(
                            "Give terms their dates on the Courses page, and add assessments from each course outline.",
                            &t,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::button("to-courses", None, "Go to Courses", &t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Courses))),
                                ))
                                .child(ui::ghost("to-projects", None, "Go to Projects", &t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Projects))),
                                )),
                        ),
                )
                .into_any_element();
        }
        let steps = div()
            .flex()
            .gap(px(6.))
            .children(STEPS.iter().enumerate().map(|(i, s)| {
                let on = i == self.step;
                ui::tag(
                    format!("{} {s}", i + 1),
                    on.then_some(crate::theme::Hue::Blue),
                    &t,
                )
                .when(!on && i > self.step, |d| d.opacity(0.5))
            }));
        let last = self.step == 4;
        let card = ui::panel(&t)
            .p(px(16.))
            .gap(px(14.))
            .child(steps)
            .child(self.step_view(&t, cx))
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("import-err", p, self.original, &t, toggle))
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_grow(1.))
                    .child(
                        ui::ghost("cancel", None, "Cancel", &t)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Settings)))),
                    )
                    .when(self.step > 0, |r| {
                        r.child(ui::ghost("back", None, "Back", &t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.step -= 1;
                                this.problem = None;
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        ui::button(
                            "next",
                            Some(if last { "check" } else { "chr" }),
                            if last { "Import" } else { "Next" },
                            &t,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.next(w, cx))),
                    ),
            );
        main_column()
            .id("import-folder")
            .overflow_y_scrollbar()
            .child(super::heading("Import a folder", "", &t))
            .child(card)
            .into_any_element()
    }
}
