//! Today: the week strip, overdue work, the Do next ranking, application deadlines and grades so
//! far.

mod exams;
mod side;

use std::collections::HashMap;

use bagel_core::courses::{self, Assessment, Course, Term};
use bagel_core::links::{self, Link, Owner};
use bagel_core::next::{self, DoNext};
use bagel_core::{calendar, grades, study};
use chrono::{Duration, NaiveDateTime};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Task, Window, div, px,
    relative,
};

use super::courses::average;
use super::files::{self, ago};
use super::{days_left, heading, main_column, percent, short_date};
use crate::shell::{Db, Nav, Page, Route, Start, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

/// A line of "Continue working", read once: drawing must not read folders.
struct Working {
    link: Link,
    name: String,
    glyph: (&'static str, Hue),
    /// Where it belongs, and "main.tex edited 40 min ago".
    detail: String,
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
    classes: Vec<bagel_core::timetable::Class>,
    now: NaiveDateTime,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for Today {}

impl Page for Today {
    fn read_again(&mut self, term: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.now = chrono::Local::now().naive_local();
        self.read_deadlines(cx);
        // another term is another page
        let same = term == self.term.as_ref().map(|t| t.id);
        cx.notify();
        same && self.load(term, cx).is_ok()
    }
}

const TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// "Wed 9 Dec", with the time when it isn't the end of the day: "Wed 9 Dec 17:00".
fn due_text(d: NaiveDateTime) -> String {
    let time = d.format(" %H:%M").to_string();
    let time = if time == " 23:59" { "" } else { &time };
    format!("{}{time}", short_date(d.date()))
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
        let conn = db(cx);
        self.term = (courses::terms(&conn)?.into_iter()).find(|t| Some(t.id) == term);
        // no term has the id 0
        let term_id = term.unwrap_or_default();
        let list = courses::courses(&conn, term_id)?;
        self.list = next::do_next(&conn, term_id, self.now)?;
        let end = self.now.date() + Duration::days(7);
        self.week = courses::term_assessments(&conn, term_id)?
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
        self.classes = bagel_core::timetable::classes_on(&conn, self.now.date())?;
        self.courses = list
            .into_iter()
            .chain(courses::projects(&conn)?)
            .map(|c| (c.id, c))
            .collect();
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
                let fresh = match (&newest, l.missing) {
                    (_, true) => "not found".to_owned(),
                    (Some(f), _) if l.kind == "file" => format!("edited {}", ago(f.modified)),
                    (Some(f), _) => format!(
                        "{} edited {}",
                        f.path
                            .file_name()
                            .map_or_default(|n| n.to_string_lossy().into_owned()),
                        ago(f.modified)
                    ),
                    (None, _) => "empty".to_owned(),
                };
                Working {
                    name,
                    glyph,
                    detail: format!("{place} · {fresh}"),
                    link: l,
                }
            })
            .collect()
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

    /// Projects are in `courses` too, and need no term.
    fn no_courses(&self) -> bool {
        self.courses.values().all(Course::is_project)
    }

    /// To the term's only course, else the palette lists "Add assessment to" each.
    fn add_assessment(&self) -> Nav {
        let mut courses = self.courses.values().filter(|c| !c.is_project());
        match (courses.next(), courses.next()) {
            (None, _) => Nav::Start(Route::Courses, Start::NewCourse),
            (Some(c), None) => Nav::Start(Route::Course(c.id), Start::NewAssessment),
            _ => Nav::Search("Add assessment"),
        }
    }

    /// "COMP1080 · Quiz · 10%", or "Kickstart · Deadline" for a project's.
    fn detail(&self, code: &str, a: &Assessment, kind: bool) -> String {
        if self
            .courses
            .get(&a.course_id)
            .is_some_and(Course::is_project)
        {
            let (word, _) = bagel_core::next::IMPORTANCE[bagel_core::next::importance(a.weight)];
            format!("{code} · Deadline · {word}")
        } else if kind {
            format!("{code} · {} · {}%", ui::kind_word(&a.kind), a.weight)
        } else {
            format!("{code} · {}%", a.weight)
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

    fn overdue(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (red, _) = t.hue(Hue::Red);
        let key = |id: i64| u64::try_from(id).unwrap_or_default();
        let n = self.list.overdue.len();
        ui::panel(t).children(self.list.overdue.iter().enumerate().map(|(i, a)| {
            let (code, _, _) = self.identity(a.course_id);
            let project = (self.courses.get(&a.course_id)).is_some_and(Course::is_project);
            let id = a.id;
            let was = a
                .due_at()
                .map_or_default(|d| format!("was due {} · ", due_text(d)));
            ui::row(t, i + 1 == n)
                .child(ui::ui_icon("alert", 15., red))
                .child(open_title(
                    id,
                    &a.title,
                    &(was + &self.detail(&code, a, false)),
                    t,
                    cx,
                ))
                .child(
                    ui::ghost(("hand-in", key(id)), None, "Hand in", t).on_click(cx.listener(
                        move |_, _, _, cx| {
                            cx.emit(Nav::Start(Route::Assessment(id), Start::HandIn));
                        },
                    )),
                )
                .child(
                    ui::button(
                        ("submit", key(id)),
                        None,
                        if project {
                            "Mark done"
                        } else {
                            "Mark submitted"
                        },
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let done = super::assessment::handin::set_status(id, "submitted", cx);
                        this.reload(cx);
                        if let Err(e) = done {
                            this.problem = Some(e.into());
                        }
                    })),
                )
        }))
    }

    fn ranked(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let n = self.list.ranked.len();
        let mut p = ui::panel(t);
        if n == 0 {
            let text = if !self.list.overdue.is_empty() {
                "Nothing else to come."
            } else if self.term.is_none() {
                "Nothing pending."
            } else {
                "Nothing pending in this term. Add assessments on a course page."
            };
            p = p.child(ui::row(t, true).child(ui::muted(text, t)));
        }
        p.children(self.list.ranked.iter().enumerate().map(|(i, r)| {
            let a = &r.assessment;
            let (code, icon, hue) = self.identity(a.course_id);
            let due = a.due_at().unwrap_or(self.now);
            ui::row(t, i + 1 == n)
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.faint)
                        .child((i + 1).to_string()),
                )
                .child(ui::badge(&icon, hue, 24., t))
                .child(open_title(
                    a.id,
                    &a.title,
                    &self.detail(&code, a, true),
                    t,
                    cx,
                ))
                .child(ui::tag(days_left(due, self.now), None, t))
                .child(
                    div()
                        .w(px(100.))
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(t.mute)
                        .child(due_text(due)),
                )
        }))
    }
}

/// A clickable title and detail that opens the assessment.
fn open_title(
    id: i64,
    title: &str,
    detail: &str,
    t: &BagelTheme,
    cx: &mut Context<Today>,
) -> impl IntoElement + use<> {
    div()
        .id(("open", u64::try_from(id).unwrap_or_default()))
        .map(|d| ui::press(d, title.to_owned(), t))
        .flex_grow(1.)
        .min_w_0()
        .cursor_pointer()
        .child({
            // what it counts for is never what is cut
            let end = detail.rfind(" · ").unwrap_or(0);
            let detail = ui::cut_before(detail, end)
                .text_size(px(11.5))
                .text_color(t.mute);
            ui::title_over(title.to_owned(), detail)
        })
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(id)))))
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
                    .on_click(cx.listener(|this, _, _, cx| cx.emit(this.add_assessment()))),
            );
        let mut left = div().flex_1().min_w_0().flex().flex_col().gap(px(12.));
        if !self.classes.is_empty() {
            left = left
                .child(ui::label("Classes today", &t))
                .child(self.classes(&t, cx));
        }
        if !self.list.overdue.is_empty() {
            left = left
                .child(ui::label(
                    format!("Overdue · {}", self.list.overdue.len()),
                    &t,
                ))
                .child(self.overdue(&t, cx));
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
            .when(self.no_courses() && self.term.is_some(), |m| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_shows_unless_it_is_the_end_of_the_day() {
        // this year goes without saying
        let year = chrono::Local::now().format("%Y");
        let d = |s| NaiveDateTime::parse_from_str(&format!("{year}-{s}"), "%Y-%m-%dT%H:%M");
        let (end, five) = (d("12-09T23:59").unwrap(), d("12-09T17:00").unwrap());
        let day = end.format("%a 9 Dec").to_string();
        assert_eq!(due_text(end), day);
        assert_eq!(due_text(five), format!("{day} 17:00"));
    }
}
