//! "Import a folder" (owner request, 10 December 2026): reads a University folder the user
//! already keeps and walks them through it one question at a time: which folder, what each
//! `Y1T1` term is called, which course folders to add and their names, what the other folders
//! are (a society, a project, a competition, or nothing), and whether Bagel should organise the
//! folder from now on. Nothing on disk is moved or renamed.

use std::path::PathBuf;

use bagel_core::courses::PROJECT_KINDS;
use bagel_core::files::{self, adopt};
use bagel_core::{Error, grades, settings};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

mod read;
mod steps;

use super::cv::{self, Left};
use super::main_column;
use crate::form::Unsaved;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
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
    /// From bagel-setup.txt.
    dates: adopt::TermDates,
    /// The dates the term will have, and which are kept or refused.
    dates_text: Vec<String>,
}

/// The folder's grading system isn't the one Bagel has.
struct GradingQ {
    file: adopt::Grading,
    now: Option<String>,
    /// Courses with a final grade, which can count for something else.
    graded: usize,
    /// The same system: how its bands differ from the ones in Bagel.
    bands: Vec<String>,
    take: bool,
}

struct CourseQ {
    term: usize,
    folder: String,
    add: bool,
    code: Entity<InputState>,
    name: Entity<InputState>,
    credits: Entity<InputState>,
    source: Source,
}

/// A folder's bagel-course.txt and the course it is for.
struct Source {
    /// The course in Bagel already, if any.
    course: Option<i64>,
    dir: PathBuf,
    file: Option<adopt::CourseFile>,
    /// What the file adds, and the lines that couldn't be read; depends on the grading system.
    notes: Vec<String>,
}

struct Place {
    /// Index of the term it is in; `None` for the top level.
    term: Option<usize>,
    /// Relative to the root.
    path: String,
    /// For the answer "Course"; `None` at the top level.
    source: Option<Source>,
}

/// A folder name that isn't a course code, with every place it appears (`Kickstart` in two terms).
struct OtherQ {
    name: String,
    places: Vec<Place>,
    /// Index into `OTHER`.
    answer: usize,
}

pub struct ImportFolder {
    root: Option<PathBuf>,
    step: usize,
    terms: Vec<TermQ>,
    courses: Vec<CourseQ>,
    others: Vec<OtherQ>,
    /// Course files that are there but can't be read, with the reason.
    unread: Vec<String>,
    grading: Option<GradingQ>,
    /// Lines of bagel-setup.txt that can't be read.
    setup_problems: Vec<String>,
    organise: bool,
    /// 0 the subfolders set in Settings, 1 Lectures and Tutorials only, 2 none.
    subs: usize,
    done: Option<adopt::Added>,
    problem: Option<Problem>,
    original: bool,
    unsaved: Unsaved,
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
        cv::guard(cx, Self::leaving);
        let mut me = Self {
            root,
            step: 0,
            terms: Vec::new(),
            courses: Vec::new(),
            others: Vec::new(),
            unread: Vec::new(),
            grading: None,
            setup_problems: Vec::new(),
            organise: files::organising(&conn).unwrap_or(false),
            subs: 0,
            done: None,
            problem: None,
            original: false,
            unsaved: Unsaved::default(),
        };
        me.settle(cx);
        me
    }

    fn answers(&self, cx: &App) -> Vec<String> {
        let terms = self.terms.iter().flat_map(|t| [&t.year, &t.name]);
        let courses = (self.courses.iter()).flat_map(|c| [&c.code, &c.name, &c.credits]);
        let mut v: Vec<String> = (terms.chain(courses))
            .map(|i| i.read(cx).value().to_string())
            .collect();
        v.extend(self.courses.iter().map(|c| c.add.to_string()));
        v.extend(self.others.iter().map(|o| o.answer.to_string()));
        v.push(format!("{} {}", self.organise, self.subs));
        v.extend(self.grading.iter().map(|g| g.take.to_string()));
        v
    }

    /// The answers now are saved, let go, or Bagel's own: leaving asks only about later changes.
    fn settle(&mut self, cx: &App) {
        self.unsaved = Unsaved::opened(self.answers(cx));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.settle(cx);
        cx.emit(Nav::Go(Route::Settings));
    }

    /// Before another page replaces this one.
    fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        let now = self.answers(cx);
        cx.notify();
        if self.unsaved.may_close(&now) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    /// Back to the first question.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        *self = Self::new(window, cx);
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
                // another folder has other terms and courses: start again from the first question
                this.root = p.into_iter().next();
                this.forget();
                this.step = 0;
                this.problem = None;
                this.settle(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn forget(&mut self) {
        self.terms.clear();
        self.courses.clear();
        self.others.clear();
        self.unread.clear();
        self.grading = None;
        self.setup_problems.clear();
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
                dates: t.dates,
                courses: Vec::new(),
            })
            .collect();
        for c in self.courses.iter().filter(|c| c.add) {
            let code = value(&c.code);
            let name = Some(value(&c.name))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| code.clone());
            let credits = grades::parse_credits(&value(&c.credits)).map_err(|_| {
                Error::Rule(format!(
                    "Give {code} its credits as a number above 0, for example 3 or 7.5."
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
                    for p in &o.places {
                        let Some(term) = p.term else {
                            return Err(Error::Rule(format!(
                                "{} is not inside a term folder, so it can't be a course. Make it a project, or skip it.",
                                o.name
                            )));
                        };
                        let file = p.source.as_ref().and_then(|s| s.file.as_ref());
                        terms[term].courses.push(adopt::PlanCourse {
                            folder: p.path.rsplit('/').next().unwrap_or(&p.path).to_owned(),
                            code: o.name.clone(),
                            name: file
                                .and_then(|f| f.name.clone())
                                .unwrap_or_else(|| o.name.clone()),
                            credits: file.and_then(|f| f.credits).unwrap_or(3.0),
                        });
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
            grading: (self.grading.as_ref())
                .filter(|g| g.take)
                .map(|g| g.file.clone()),
            terms,
            projects,
        })
    }

    fn terms_named(&self, cx: &App) -> bagel_core::Result<()> {
        self.terms.iter().try_for_each(|t| {
            let (y, n) = (t.year.read(cx).value(), t.name.read(cx).value());
            if y.trim().is_empty() || n.trim().is_empty() {
                Err(Error::Rule(format!(
                    "Name the year and term for {}.",
                    t.found.folder
                )))
            } else {
                Ok(())
            }
        })
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let r = match self.step {
            0 if self.terms.is_empty() => self.read(window, cx).map(|()| self.settle(cx)),
            1 => self.terms_named(cx).and_then(|()| self.read_notes(cx)),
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
        self.settle(cx);
        cx.emit(Nav::Changed);
        Ok(())
    }
}

impl ImportFolder {
    /// What the import added and skipped.
    fn done_view(a: &adopt::Added, t: &BagelTheme, cx: &mut Context<Self>) -> AnyElement {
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
        let from_files = Some(a.from_files())
            .filter(|l| !l.is_empty())
            .map(|l| format!("From {} files: {l}.", adopt::COURSE_FILE));
        let setup: Vec<String> = [
            a.grading.then(|| "the grading system".to_owned()),
            (a.dated > 0).then(|| {
                format!(
                    "dates for {} term{}",
                    a.dated,
                    if a.dated == 1 { "" } else { "s" }
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect();
        let setup = (!setup.is_empty())
            .then(|| format!("From {}: {}.", adopt::SETUP_FILE, setup.join(" and ")));
        let skipped =
            (!a.problems.is_empty()).then(|| format!("Skipped: {}", a.problems.join(" · ")));
        main_column()
                .child(super::heading("Import a folder", "", t))
                .child(
                    ui::panel(t)
                        .p(px(16.))
                        .gap(px(10.))
                        .child(question("Done", t))
                        .child(ui::muted(line, t))
                        .when_some(setup, |c, l| c.child(ui::muted(l, t)))
                        .when_some(from_files, |c, l| c.child(ui::muted(l, t)))
                        .when_some(skipped, |c, l| c.child(ui::muted(l, t)))
                        .child(ui::muted(
                            "Check each term's dates on the Courses page, and add what is missing from each course outline.",
                            t,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(ui::button("to-courses", None, "Go to Courses", t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Courses))),
                                ))
                                .child(ui::ghost("to-projects", None, "Go to Projects", t).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Projects))),
                                )),
                        ),
                )
                .into_any_element()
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
            return Self::done_view(a, &t, cx);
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
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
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
        let page = main_column()
            .id("import-folder")
            .overflow_y_scrollbar()
            .child(super::heading("Import a folder", "", &t))
            .child(card);
        self.unsaved
            .above(page, &t, Self::discard, |s, _, _| s.unsaved.keep(), cx)
            .into_any_element()
    }
}
