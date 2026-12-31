//! "Import a folder" (owner request, 10 December 2026): reads a University folder the user
//! already keeps and walks them through it one question at a time: which folder, what each
//! `Y1T1` term is called, which course folders to add and their names, what the other folders
//! are (a society, a project, a competition, or nothing), and whether Bagel should organise the
//! folder from now on. Nothing on disk is moved or renamed.

use std::path::PathBuf;

use bagel_core::courses::Term;
use bagel_core::files::{self, adopt};
use bagel_core::{Error, settings};
use gpui_kit::component::input::InputState;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

mod organise;
mod read;
mod steps;

use super::cv::{self, Left};
use super::main_column;
use crate::form::{self, Unsaved};
use crate::shell::{Nav, Page, Route, db};
use crate::ui::{self, Problem};

const STEPS: [&str; 5] = ["Folder", "Terms", "Courses", "Other folders", "Organising"];
/// The answers for a folder that is not a course code.
const OTHER: [&str; 5] = ["Skip", "Course", "Project", "Society", "Competition"];

struct TermQ {
    found: adopt::FoundTerm,
    year: Entity<InputState>,
    name: Entity<InputState>,
    /// The term Bagel already has for this folder, by the folder or its place in the year.
    known: Option<Term>,
    /// The user says it is another term than `known`.
    other: bool,
    /// Its first and last day, from bagel-setup.txt until something else is typed.
    starts: Entity<InputState>,
    ends: Entity<InputState>,
    /// From bagel-setup.txt.
    exams: Option<(chrono::NaiveDate, chrono::NaiveDate)>,
    /// The dates the term will have, and which are kept or refused.
    dates_text: Vec<String>,
}

/// The folder's grading system isn't the one Bagel has.
struct GradingQ {
    file: adopt::Grading,
    now: Option<String>,
    /// Its bands that differ from the ones in Bagel or, for another system, from its usual ones.
    bands: Vec<String>,
    /// What happens to final grades already in Bagel; empty for nothing.
    changes: String,
    take: bool,
}

/// A folder that is a course, or can be answered as one.
struct CourseQ {
    term: usize,
    folder: String,
    add: bool,
    code: Entity<InputState>,
    name: Entity<InputState>,
    credits: Entity<InputState>,
    /// Its bagel-course.txt.
    file: Option<adopt::FileText>,
    /// The course Bagel has for it.
    known: Option<adopt::Known>,
    /// What the file adds, and what of it can't be used.
    notes: Vec<String>,
    /// Bagel has it, and there is nothing new to say about it.
    quiet: bool,
    /// Skipped in an import before this one.
    before: bool,
}

struct Place {
    /// Index of the term it is in; `None` for the top level.
    term: Option<usize>,
    /// Relative to the root.
    path: String,
    /// For the answer "Course"; `None` at the top level.
    course: Option<CourseQ>,
    /// Bagel has a course with this code in this term.
    have: bool,
}

/// A folder name that isn't a course code, with every place it appears (`Kickstart` in two terms).
struct OtherQ {
    name: String,
    places: Vec<Place>,
    /// Index into `OTHER`.
    answer: usize,
    /// Skipped in an import before this one.
    before: bool,
}

#[allow(clippy::struct_excessive_bools)] // each is an answer or a state of its own
pub struct ImportFolder {
    root: Option<PathBuf>,
    step: usize,
    terms: Vec<TermQ>,
    courses: Vec<CourseQ>,
    others: Vec<OtherQ>,
    /// The folders with nothing new, and those skipped before, are listed too.
    unfold: bool,
    /// The names of the terms Bagel has.
    have: Vec<(String, String)>,
    /// Course files that are there but can't be read, with the reason.
    unread: Vec<String>,
    grading: Option<GradingQ>,
    /// Lines of bagel-setup.txt that can't be read.
    setup_problems: Vec<String>,
    organise: bool,
    /// The University folder Bagel organises, and how the chosen one stands to it.
    home: Option<PathBuf>,
    stands: adopt::Root,
    /// 0 the subfolders set in Settings, 1 the first two of them, 2 none.
    subs: usize,
    /// What the import would add with these answers.
    shown: adopt::Added,
    /// The folder is being read.
    reading: bool,
    done: Option<adopt::Added>,
    problem: Option<Problem>,
    original: bool,
    unsaved: Unsaved,
    /// Has the keyboard when no field does, so Enter and Escape count on every step.
    focus: FocusHandle,
}

impl EventEmitter<Nav> for ImportFolder {}

impl Page for ImportFolder {
    fn read_again(&mut self, _: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        // only the chosen folder so far, and that isn't in the data
        cx.notify();
        true
    }
}

impl ImportFolder {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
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
            unfold: false,
            have: Vec::new(),
            unread: Vec::new(),
            grading: None,
            setup_problems: Vec::new(),
            organise: false,
            home: None,
            stands: adopt::Root::Same,
            subs: 0,
            shown: adopt::Added::default(),
            reading: false,
            done: None,
            problem: None,
            original: false,
            unsaved: Unsaved::default(),
            focus,
        };
        me.settle(cx);
        me
    }

    fn answers(&self, cx: &App) -> Vec<String> {
        let terms = self
            .terms
            .iter()
            .flat_map(|t| [&t.year, &t.name, &t.starts, &t.ends]);
        let courses = self
            .all_courses()
            .flat_map(|c| [&c.code, &c.name, &c.credits]);
        let mut v: Vec<String> = (terms.chain(courses))
            .map(|i| i.read(cx).value().to_string())
            .collect();
        v.extend(self.courses.iter().map(|c| c.add.to_string()));
        v.extend(self.terms.iter().map(|t| t.other.to_string()));
        v.extend(self.others.iter().map(|o| o.answer.to_string()));
        v.push(format!("{} {}", self.organise, self.subs));
        v.extend(self.grading.iter().map(|g| g.take.to_string()));
        v
    }

    /// Every folder that is a course or can be one.
    fn all_courses(&self) -> impl Iterator<Item = &CourseQ> {
        let places = self.others.iter().flat_map(|o| &o.places);
        (self.courses.iter()).chain(places.filter_map(|p| p.course.as_ref()))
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
        crate::pick::here(false, "Choose", window, cx, |this, p, _, cx| {
            // another folder has other terms and courses: start again from the first question
            this.root = Some(p);
            this.forget();
            this.step = 0;
            this.reading = false;
            this.problem = None;
            this.settle(cx);
            cx.notify();
        });
    }

    fn forget(&mut self) {
        self.terms.clear();
        self.courses.clear();
        self.others.clear();
        self.unfold = false;
        self.unread.clear();
        self.grading = None;
        self.setup_problems.clear();
    }

    /// Every term has a name, and two folders don't have the same one.
    fn terms_named(&self, cx: &App) -> bagel_core::Result<()> {
        let mut had: Vec<(String, &adopt::FoundTerm)> = Vec::new();
        for t in &self.terms {
            let (y, n) = t.called(cx);
            if y.is_empty() || n.is_empty() {
                return Err(Error::Rule(format!(
                    "Name the year and term for {}.",
                    t.label()
                )));
            }
            if let Err(e) = t.dates(cx) {
                return Err(Error::Rule(format!("{}: {e}", t.label())));
            }
            let called = format!("{y} · {n}");
            // `Y1T1` and `Y1-T1` are one term written twice
            let twice = (had.iter())
                .find(|(c, f)| c.to_lowercase() == called.to_lowercase() && !f.same_term(&t.found));
            if let Some((_, first)) = twice {
                return Err(Error::Rule(format!(
                    "{} and {} are both called {called}. Give one of them another year or name.",
                    first.folder,
                    t.label()
                )));
            }
            had.push((called, &t.found));
        }
        Ok(())
    }

    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let r = match self.step {
            0 if self.terms.is_empty() => return self.start(window, cx),
            4 => self.import(cx),
            1 => self.terms_named(cx).and_then(|()| self.look(1, cx)),
            step => self.look(step, cx),
        };
        match r {
            Ok(()) if self.step < 4 => {
                self.step += 1;
                // the field that had the keyboard may be on the step before
                window.focus(&self.focus, cx);
            }
            Ok(()) => {}
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    /// Reads the folder on another thread, since a cloud drive may have to fetch each course file,
    /// then goes to the Terms step.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else {
            self.problem = Some(Error::Rule("Choose the folder first.".into()).into());
            return cx.notify();
        };
        if std::mem::replace(&mut self.reading, true) {
            return;
        }
        // what another computer imported counts as already in Bagel
        crate::sync::now(cx);
        let folder = root.clone();
        let scan = cx.background_spawn(async move { adopt::scan(&folder) });
        cx.spawn_in(window, async move |this, cx| {
            let scan = scan.await;
            this.update_in(cx, |this, window, cx| {
                // another folder was chosen meanwhile
                if !this.reading || this.root.as_ref() != Some(&root) {
                    return;
                }
                this.reading = false;
                match this.read(&root, scan, window, cx) {
                    Ok(()) => this.step = 1,
                    Err(e) => {
                        this.forget();
                        this.problem = Some(e.into());
                    }
                }
                this.settle(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn import(&mut self, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let plan = self.plan(4, cx)?;
        let added = adopt::import(&db(cx), &plan)?;
        self.remember_skipped(cx);
        self.done = Some(added);
        self.settle(cx);
        cx.emit(Nav::Changed);
        Ok(())
    }
}

impl TermQ {
    /// Its folder.
    fn label(&self) -> String {
        match self.found.folder.as_str() {
            "" => "the course folders at the top".to_owned(),
            f => f.to_owned(),
        }
    }

    /// Bagel has it with both dates, which stay.
    fn dated(&self) -> bool {
        let known = self.known.as_ref().filter(|_| !self.other);
        known.is_some_and(|k| k.starts.is_some() && k.ends.is_some())
    }

    fn dates(&self, cx: &App) -> bagel_core::Result<adopt::TermDates> {
        let value = |i: &Entity<InputState>| i.read(cx).value();
        let (starts, ends) = super::term_dates(&value(&self.starts), &value(&self.ends))?;
        if starts.zip(ends).is_some_and(|(s, e)| e < s) {
            return Err(Error::Rule("the end date is before the start.".into()));
        }
        Ok(adopt::TermDates {
            starts,
            ends,
            exams: self.exams,
        })
    }

    /// Its year and name as they will be in Bagel.
    fn called(&self, cx: &App) -> (String, String) {
        let value = |i: &Entity<InputState>| i.read(cx).value().trim().to_owned();
        match &self.known {
            Some(k) if !self.other => (k.year.clone(), k.name.clone()),
            _ => (value(&self.year), value(&self.name)),
        }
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
                            match (last, self.reading) {
                                (true, _) => "Import",
                                (_, true) => "Reading the folder…",
                                _ => "Next",
                            },
                            &t,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.next(w, cx))),
                    ),
            );
        // unlike Cancel, a key pressed by mistake asks first when there are answers to lose
        let escape = |_: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            cx.emit(Nav::Go(Route::Settings));
        };
        let card = form::keys(card, Self::next, escape, cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                // in a field or on a button Enter is theirs
                if e.keystroke.key == "enter" && !e.is_held && this.focus.is_focused(window) {
                    this.next(window, cx);
                }
            }));
        let page = main_column()
            .overflow_y_scrollbar()
            // each step starts at its top
            .id(("import-folder", self.step))
            .child(super::heading("Import a folder", "", &t))
            .child(card);
        self.unsaved
            .above(page, &t, Self::discard, |s, _, _| s.unsaved.keep(), cx)
            .into_any_element()
    }
}
