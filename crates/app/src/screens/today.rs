//! Today: the week strip, the add row, overdue work, the Do next ranking, application deadlines and grades so
//! far.

mod exams;
mod side;
#[cfg(test)]
mod tests;
mod work;

use std::collections::HashMap;

use bagel_core::courses::{self, Assessment, Course, Term};
use bagel_core::links::{self, Link, Owner};
use bagel_core::next::{self, DoNext};
use bagel_core::rusqlite::Connection;
use bagel_core::steps::{self, Step};
use bagel_core::{calendar, grades, settings, study, timetable};
use chrono::{Duration, NaiveDateTime};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Subscription, Task,
    Window, div, px, relative,
};

use super::add_row::{AddRow, Added};
use super::courses::average;
use super::cv::Left;
use super::files::{self, ago};
use super::{days_left, heading, main_column, percent, short_date};
use crate::shell::{Db, Nav, Page, Route, Start, db};
use crate::theme::Hue;
use crate::ui::{self, Problem, hue_of};

/// A line of "Continue working", read once: drawing must not read folders.
struct Working {
    link: Link,
    name: String,
    glyph: (&'static str, Hue),
    /// Where it belongs.
    place: String,
    /// Its newest file, whose age is counted when drawn.
    newest: Option<links::FileTime>,
}

impl Working {
    /// "Lab report · main.tex edited 40 min ago".
    fn detail(&self) -> String {
        let fresh = match (&self.newest, self.link.missing) {
            (_, true) => "not found. Open it to relink".to_owned(),
            (Some(f), _) if self.link.kind == "file" => format!("edited {}", ago(f.modified)),
            (Some(f), _) => format!(
                "{} edited {}",
                f.path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned()),
                ago(f.modified)
            ),
            (None, _) => "empty".to_owned(),
        };
        format!("{} · {fresh}", self.place)
    }
}

type Newest = (String, (&'static str, Hue), Link, Option<links::FileTime>);

pub struct Today {
    term: Option<Term>,
    courses: HashMap<i64, Course>,
    list: DoNext,
    week: Vec<Assessment>,
    /// Each with the first line of its notes.
    exams: Vec<(Assessment, String)>,
    grades: Vec<(Course, Option<f64>)>,
    /// Applications in planning or drafting due within 30 days, or overdue.
    /// Each with the number of its reference letters still to come.
    deadlines: Vec<(usize, bagel_core::cv::Application)>,
    gpa: Option<(String, String)>,
    /// `None` until the linked folders have been read.
    working: Option<Vec<Working>>,
    reading: Option<Task<()>>,
    classes: Vec<timetable::Class>,
    /// The next day's with classes, when today has none left.
    next_classes: Vec<timetable::Class>,
    /// The classes of the next seven days, while that list is open.
    week_classes: Option<Vec<timetable::Class>>,
    /// The backups are on this disk only, and the line that says so wasn't closed.
    backups_here: bool,
    /// "2 of 5 steps · next: draft the method", by assessment.
    steps: HashMap<i64, String>,
    /// The term of courses shown from another one, by course.
    elsewhere: HashMap<i64, String>,
    /// The open add row.
    add: Option<(Entity<AddRow>, Subscription)>,
    /// The assessment just added: its icon pops once.
    pulse: Option<i64>,
    /// All of Do next shows.
    all: bool,
    /// Handed in and not marked yet, and whether that list is open.
    waiting: (Vec<Assessment>, bool),
    /// A term that ended lately, and how many of its courses have no final grade.
    ungraded: Option<(Term, usize)>,
    now: NaiveDateTime,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for Today {}

/// How many days after a term Today asks for its final grades.
const GRADES_OUT: i64 = 60;
impl Page for Today {
    fn read_again(&mut self, term: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.now = chrono::Local::now().naive_local();
        self.read_deadlines(cx);
        // another term is another page
        let same = term == self.term.as_ref().map(|t| t.id);
        cx.notify();
        let read = same && self.load(term, cx).is_ok();
        if let Some((row, _)) = self.add.as_ref().filter(|_| read) {
            let choices = self.choices();
            row.update(cx, |row, cx| row.choose_from(choices, cx));
        }
        read
    }
}

const TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// "2 of 5 steps · next: draft the method".
fn steps_text(steps: &[Step]) -> String {
    let done = steps.iter().filter(|s| s.done).count();
    let next = steps.iter().find(|s| !s.done);
    let next = next.map_or_default(|s| format!(" · next: {}", s.text));
    format!("{done} of {} steps{next}", steps.len())
}

impl Today {
    pub fn new(term_id: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut me = Self {
            term: None,
            courses: HashMap::new(),
            list: DoNext::default(),
            week: Vec::new(),
            exams: Vec::new(),
            grades: Vec::new(),
            deadlines: Vec::new(),
            gpa: None,
            working: None,
            reading: None,
            classes: Vec::new(),
            next_classes: Vec::new(),
            week_classes: None,
            backups_here: false,
            steps: HashMap::new(),
            elsewhere: HashMap::new(),
            add: None,
            pulse: None,
            all: false,
            waiting: Default::default(),
            ungraded: None,
            now: chrono::Local::now().naive_local(),
            problem: None,
            original: false,
        };
        // applications have no term, so they show between terms too
        me.read_deadlines(cx);
        if let Err(e) = me.load(term_id, cx) {
            me.problem = Some(e.into());
        }
        // Today is often the page left open overnight. The wall clock is compared, not the time
        // waited, so a wake from sleep is noticed within one tick too.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        super::cv::guard(cx, Self::leaving);
        me
    }

    /// Moves on to the current minute; reads everything again on a new day, or when something
    /// has just become overdue.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = chrono::Local::now().naive_local();
        let new_day = now.date() != self.now.date();
        self.now = now;
        let passed = self
            .list
            .ranked
            .iter()
            .any(|r| r.assessment.due_at().is_some_and(|d| d < now));
        if new_day || passed {
            self.problem = None;
            if new_day {
                self.read_deadlines(cx);
                cx.emit(Nav::NewDay);
            }
            self.load_again(cx);
        } else if self.next_classes.is_empty()
            && let Err(e) = self.read_next_classes(&db(cx))
        {
            self.problem = Some(e.into());
        }
        cx.notify();
    }

    fn read_deadlines(&mut self, cx: &mut Context<Self>) {
        match bagel_core::cv::upcoming_deadlines(&db(cx), self.now.date(), 30) {
            Ok(due) => {
                let conn = db(cx);
                let waiting = |a: &bagel_core::cv::Application| {
                    let letters = bagel_core::cv::application_letters(&conn, a.id);
                    letters.map_or(0, |l| l.iter().filter(|l| l.status != "received").count())
                };
                self.deadlines = due.into_iter().map(|a| (waiting(&a), a)).collect();
            }
            Err(e) => self.problem = Some(e.into()),
        }
    }

    /// Without a term there are still the projects' deadlines and the classes.
    fn load(&mut self, term: Option<i64>, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        files::follow_projects(cx);
        let conn = db(cx);
        let terms = courses::terms(&conn)?;
        self.term = terms.iter().find(|t| Some(t.id) == term).cloned();
        // no term has the id 0
        let term_id = term.unwrap_or_default();
        let list = courses::courses(&conn, term_id)?;
        self.list = next::do_next(&conn, term_id, self.now)?;
        self.waiting.0 = next::waiting(&conn, term_id)?;
        self.ungraded = None;
        let today = self.now.date();
        for t in &terms {
            if t.ends
                .is_some_and(|e| today - e <= Duration::days(GRADES_OUT))
            {
                let list = courses::courses(&conn, t.id)?;
                let n = courses::without_grade(t, &list, today).len();
                self.ungraded = (n > 0).then(|| (t.clone(), n)).or(self.ungraded.take());
            }
        }
        let end = self.now.date() + Duration::days(7);
        self.week = courses::to_do(&conn, term_id, self.now)?
            .into_iter()
            .filter(|a| {
                a.status == "pending"
                    && a.due_at()
                        .is_some_and(|d| d.date() >= self.now.date() && d.date() < end)
            })
            .collect();
        self.exams = match &self.term {
            Some(term) => courses::exams_ahead(&conn, term, self.now)?,
            None => Vec::new(),
        };
        self.grades = list
            .iter()
            .map(|c| Ok((c.clone(), courses::standing(&conn, c.id)?.so_far)))
            .collect::<bagel_core::Result<_>>()?;
        let left_out = grades::left_out(&conn, &list)?;
        self.gpa = study::gpa(&conn, &list)?.map(|(scale, g)| {
            let mut label = scale.word().to_owned();
            if g.projected {
                label = format!("Projected {label}");
            }
            if !left_out.is_empty() {
                label = format!(
                    "{label}, without {} (final grade not in this scale)",
                    left_out.join(", ")
                );
            }
            (label, average(scale, &g))
        });
        self.read_working(links::term_links(&conn, term_id)?, cx);
        self.classes = timetable::classes_on(&conn, self.now.date())?;
        self.read_next_classes(&conn)?;
        if self.week_classes.is_some() {
            self.week_classes = Some(self.read_week_classes(&conn)?);
        }
        self.backups_here = !list.is_empty() && backups_here(&conn)?;
        self.courses = list
            .into_iter()
            .chain(courses::projects(&conn)?)
            .map(|c| (c.id, c))
            .collect();
        self.elsewhere.clear();
        let (late, ranked) = (&self.list.overdue, self.list.ranked.iter());
        let work = (late.iter().chain(&self.list.past)).chain(ranked.map(|r| &r.assessment));
        for id in work.chain(&self.week).map(|a| a.course_id) {
            if self.courses.contains_key(&id) {
                continue;
            }
            let c = courses::course(&conn, id)?;
            if let Some(t) = terms.iter().find(|t| Some(t.id) == c.term_id) {
                self.elsewhere.insert(id, t.name.clone());
            }
            self.courses.insert(id, c);
        }
        self.steps.clear();
        for id in self.list.ranked.iter().map(|r| r.assessment.id) {
            let steps = steps::steps(&conn, id)?;
            if !steps.is_empty() {
                self.steps.insert(id, steps_text(&steps));
            }
        }
        Ok(())
    }

    /// The newest of these, for "Continue working". Every linked folder is walked, so that is done
    /// in the background; what was read before shows until then.
    fn read_working(&mut self, list: Vec<Link>, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async move {
            (links::by_newest(list).into_iter().take(5))
                .map(|(l, newest)| {
                    (
                        files::link_name(&l),
                        files::glyph(&l.kind, &l.path),
                        l,
                        newest,
                    )
                })
                .collect::<Vec<_>>()
        });
        // a read still going on for the page as it was is dropped
        self.reading = Some(cx.spawn(async move |this, cx| {
            let newest = work.await;
            this.update(cx, |this, cx| {
                // locked meanwhile: the page goes with it
                if cx.has_global::<Db>() {
                    this.working = Some(Self::working(newest, cx));
                }
                this.reading = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn working(newest: Vec<Newest>, cx: &Context<Self>) -> Vec<Working> {
        let conn = db(cx);
        newest
            .into_iter()
            .map(|(name, glyph, l, newest)| {
                let place = match l.owner {
                    Owner::Course(id) => courses::course(&conn, id)
                        .ok()
                        .map(|c| c.short().to_owned()),
                    Owner::Assessment(id) => courses::assessment(&conn, id).ok().map(|a| a.title),
                }
                .unwrap_or_default();
                Working {
                    name,
                    glyph,
                    place,
                    newest,
                    link: l,
                }
            })
            .collect()
    }

    fn read_next_classes(&mut self, conn: &Connection) -> bagel_core::Result<()> {
        self.next_classes = if self.classes.iter().all(|c| c.ends < self.now) {
            timetable::next_classes(conn, self.now.date())?
        } else {
            Vec::new()
        };
        Ok(())
    }

    fn load_again(&mut self, cx: &mut Context<Self>) {
        if let Err(e) = self.load(self.term.as_ref().map(|t| t.id), cx) {
            self.problem = Some(e.into());
        }
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.problem = None;
        self.load_again(cx);
        cx.emit(Nav::Changed);
        cx.notify();
    }

    /// What can be added to: the term's courses come first, then the projects.
    fn choices(&self) -> Vec<Course> {
        let mut choices: Vec<Course> = self.grades.iter().map(|(c, _)| c.clone()).collect();
        let mut projects: Vec<_> = (self.courses.values())
            .filter(|c| c.is_project() && !c.archived)
            .cloned()
            .collect();
        projects.sort_by(|a, b| a.name.cmp(&b.name));
        choices.extend(projects);
        choices
    }

    /// Opens the add row, or closes it.
    fn toggle_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.add.is_some() {
            self.close_add(cx);
            return;
        }
        if self.grades.is_empty() {
            return cx.emit(Nav::Start(Route::Courses, Start::NewCourse));
        }
        let choices = self.choices();
        let row = cx.new(|cx| AddRow::new(None, choices, window, cx));
        row.update(cx, |row, cx| row.focus(window, cx));
        let sub = cx.subscribe(&row, |this, _, added, cx| match added {
            Added::Yes(id) => {
                this.pulse = Some(*id);
                this.reload(cx);
                if let Ok(a) = courses::assessment(&db(cx), *id) {
                    let (code, _, _) = this.identity(a.course_id);
                    cx.emit(Nav::Say(format!("Added {} to {code}", a.title).into()));
                }
            }
            Added::No => {}
            Added::Escape => {
                this.close_add(cx);
            }
        });
        self.add = Some((row, sub));
        cx.notify();
    }

    /// Closes the add row, or it asks about what is typed in it. `false` means it asks.
    fn close_add(&mut self, cx: &mut Context<Self>) -> bool {
        let row = self.add.as_ref().map(|(row, _)| row.clone());
        let closes = row.is_none_or(|row| row.update(cx, AddRow::may_close));
        if closes {
            self.add = None;
        }
        cx.notify();
        closes
    }

    /// Before another page replaces this one.
    fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        if self.close_add(cx) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    fn identity(&self, course_id: i64) -> (String, String, Hue) {
        self.courses.get(&course_id).map_or_else(
            || (String::new(), "book".into(), Hue::Blue),
            |c| {
                (
                    c.short().to_owned(),
                    c.icon_or_default().to_owned(),
                    hue_of(c.hue.as_deref()),
                )
            },
        )
    }
}

/// No backup folder was chosen, so they are beside the data; a shared folder has a copy elsewhere.
fn backups_here(conn: &Connection) -> bagel_core::Result<bool> {
    Ok(settings::get(conn, settings::BACKUP_FOLDER)?.is_none()
        && settings::get(conn, settings::BACKUP_LINE)?.is_none()
        && !bagel_core::sync::is_on(conn)?)
}

impl Render for Today {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        // below this the two columns are too narrow for a title and its detail: stack them
        let narrow = window.viewport_size().width < px(1000.);
        let detail = self.term.as_ref().map_or_else(String::new, |term| {
            match calendar::week_of(term.starts, term.ends, self.now.date()) {
                Some(w) => format!("{} · {} · week {w}", term.year, term.name),
                None => format!("{} · {}", term.year, term.name),
            }
        });
        let exams = self
            .term
            .as_ref()
            .and_then(|term| calendar::exam_note(term.exams, self.now.date()));
        let head = heading(self.now.format("%A %-d %B").to_string(), detail, &t)
            // the year, term and week go whole to a second line rather than cut short
            .flex_wrap()
            .when_some(exams, |h, n| h.child(ui::tag(n, Some(Hue::Amber), &t)))
            .child(
                ui::button("add", Some("plus"), "Add assessment", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.toggle_add(w, cx))),
            );
        let mut left = div().flex_1().min_w_0().flex().flex_col().gap(px(12.));
        left = left
            .children(self.classes_part(&t, cx))
            .children(self.ungraded_term(&t, cx));
        for (past, word, n) in [
            (false, "Overdue", self.list.overdue.len()),
            (true, "Took place", self.list.past.len()),
        ] {
            if n > 0 {
                left = left
                    .child(ui::label(format!("{word} · {n}"), &t))
                    .child(self.behind(past, &t, cx));
            }
        }
        left = left
            .child(ui::label(
                "Do next · weight ÷ days left, raised when a course is behind",
                &t,
            ))
            .child(self.ranked(&t, cx));
        let right = div()
            .when(!narrow, |r| r.w(relative(0.45)).flex_none())
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(self.exams(&t, cx))
            .when(!self.deadlines.is_empty(), |r| {
                r.child(ui::label(
                    format!("Applications due · {}", self.deadlines.len()),
                    &t,
                ))
                .child(self.deadlines(&t, cx))
            })
            .child(ui::label("Continue working", &t))
            .child(self.continue_working(&t, cx))
            .child(ui::label("Grades so far · the line marks your target", &t))
            .child(self.grades(&t));
        let add = self.add.as_ref().map(|(row, _)| row.clone());
        let add = add.map(|row| crate::motion::reveal("add-reveal", row, window, cx));
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        main_column()
            .id("today")
            .overflow_y_scroll()
            .child(head)
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("today-err", p, self.original, &t, toggle))
            })
            .children(add.map(|row| div().flex_none().child(row)))
            .when(self.backups_here, |m| m.child(Self::backup_line(&t, cx)))
            .child(self.week_strip(narrow, &t, cx))
            .child(
                div()
                    .flex()
                    .when(narrow, Styled::flex_col)
                    .gap(px(14.))
                    .items_start()
                    .when(narrow, Styled::items_stretch)
                    .child(left)
                    .child(right),
            )
            .when(self.grades.is_empty() && self.term.is_some(), |m| {
                m.child(
                    ui::panel(&t)
                        .p(px(16.))
                        .gap(px(10.))
                        .child(ui::muted("No courses in this term yet.", &t))
                        .child(div().flex().child(
                            ui::button("add-course", Some("plus"), "Add a course", &t).on_click(
                                cx.listener(|_, _, _, cx| {
                                    cx.emit(Nav::Start(Route::Courses, Start::NewCourse));
                                }),
                            ),
                        )),
                )
            })
            .into_any_element()
    }
}
