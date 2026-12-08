//! Today: the week strip, overdue work, the Do next ranking, and grades so far.

use std::collections::HashMap;

use bagel_core::courses::{self, Assessment, Course, Term};
use bagel_core::links::{self, Link, Owner};
use bagel_core::next::{self, DoNext};
use bagel_core::study;
use chrono::{Duration, NaiveDateTime};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled, Window, div, px, relative,
};

use super::files::{self, ago};
use super::{days_left, heading, main_column, percent, short_date};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

pub struct Today {
    term: Option<Term>,
    courses: HashMap<i64, Course>,
    list: DoNext,
    week: Vec<Assessment>,
    grades: Vec<(Course, Option<f64>)>,
    gpa: Option<(String, String)>,
    /// Continue working: a link, where it belongs, and "main.tex edited 40 min ago".
    working: Vec<(Link, String, String)>,
    now: NaiveDateTime,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for Today {}

impl Today {
    pub fn new(term_id: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut me = Self {
            term: None,
            courses: HashMap::new(),
            list: DoNext::default(),
            week: Vec::new(),
            grades: Vec::new(),
            gpa: None,
            working: Vec::new(),
            now: chrono::Local::now().naive_local(),
            problem: None,
            original: false,
        };
        if let Some(id) = term_id
            && let Err(e) = me.load(id, cx)
        {
            me.problem = Some(e.into());
        }
        me
    }

    fn load(&mut self, term_id: i64, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        self.term = courses::terms(&conn)?.into_iter().find(|t| t.id == term_id);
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
        self.grades = list
            .iter()
            .map(|c| Ok((c.clone(), courses::standing(&conn, c.id)?.so_far)))
            .collect::<bagel_core::Result<_>>()?;
        self.gpa = study::gpa(&conn, &list)?.map(|(scale, g)| {
            let what = if scale == bagel_core::grades::Scale::Wam {
                "WAM"
            } else {
                "GPA"
            };
            let value = if scale == bagel_core::grades::Scale::Wam {
                percent(g.value)
            } else {
                format!("{:.2}", g.value)
            };
            (
                format!("{}{what}", if g.projected { "Projected " } else { "" }),
                value,
            )
        });
        self.working = links::continue_working(&conn, term_id)?
            .into_iter()
            .take(5)
            .map(|(l, newest)| {
                let place = match l.owner {
                    Owner::Course(id) => list.iter().find(|c| c.id == id).map(|c| c.code.clone()),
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
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        ago(f.modified)
                    ),
                    (None, _) => "empty".to_owned(),
                };
                (l, place, fresh)
            })
            .collect();
        self.courses = list.into_iter().map(|c| (c.id, c)).collect();
        Ok(())
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.term.as_ref().map(|t| t.id)
            && let Err(e) = self.load(id, cx)
        {
            self.problem = Some(e.into());
        }
        cx.emit(Nav::Changed);
        cx.notify();
    }

    fn continue_working(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut p = ui::panel(t);
        if self.working.is_empty() {
            return p.child(ui::row(t, true).child(ui::muted(
                "Link a folder or file to an assessment and it shows here.",
                t,
            )));
        }
        let me = cx.entity();
        let n = self.working.len();
        for (i, (l, place, fresh)) in self.working.iter().enumerate() {
            let (glyph, hue) = files::glyph(&l.kind, &l.path);
            let (k, fill) = t.hue(hue);
            let path = l.path.clone();
            let spectrum = l.kind == "spectrum" || l.spectrum_id.is_some();
            let me = me.clone();
            p = p.child(
                div()
                    .id(("work", i))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .child(
                        ui::row(t, i + 1 == n)
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(7.))
                                    .bg(fill)
                                    .child(ui::ui_icon(glyph, 14., k)),
                            )
                            .child(ui::title_detail(
                                files::link_name(l),
                                format!("{place} · {fresh}"),
                                t,
                            )),
                    )
                    .on_click(move |_, _, cx| {
                        if spectrum {
                            let me = me.clone();
                            let say: files::Say = std::rc::Rc::new(move |text, cx| {
                                me.update(cx, |_, cx| cx.emit(Nav::Say(text.into())));
                            });
                            files::open_in_spectrum(path.clone(), say, cx);
                        } else {
                            cx.open_with_system(&path);
                        }
                    }),
            );
        }
        p
    }

    fn identity(&self, course_id: i64) -> (String, String, Hue) {
        self.courses.get(&course_id).map_or_else(
            || (String::new(), "book".into(), Hue::Blue),
            |c| {
                (
                    c.code.clone(),
                    c.icon.clone().unwrap_or_else(|| "book".into()),
                    hue_of(c.hue.as_deref()),
                )
            },
        )
    }

    fn week_strip(&self, t: &BagelTheme) -> impl IntoElement + use<> {
        let today = self.now.date();
        div().flex().gap(px(6.)).children((0..7).map(|i| {
            let day = today + Duration::days(i);
            let mut cell = div()
                .flex_1()
                .min_w_0()
                .min_h(px(52.))
                .px(px(8.))
                .py(px(6.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .bg(t.panel)
                .border_1()
                .border_color(if i == 0 { t.accent } else { t.line })
                .rounded(px(9.))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.mute)
                        .child(day.format("%a %-d").to_string()),
                );
            if i == 0 {
                cell = cell.child(ui::muted("Today", t));
            }
            for a in self
                .week
                .iter()
                .filter(|a| a.due_at().is_some_and(|d| d.date() == day))
            {
                let (_, _, hue) = self.identity(a.course_id);
                cell = cell.child(
                    ui::tag(a.title.clone(), Some(hue), t)
                        .max_w_full()
                        .overflow_hidden(),
                );
            }
            cell
        }))
    }

    fn overdue(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (red, _) = t.hue(Hue::Red);
        let n = self.list.overdue.len();
        ui::panel(t).children(self.list.overdue.iter().enumerate().map(|(i, a)| {
            let (code, _, _) = self.identity(a.course_id);
            let id = a.id;
            let was = a
                .due_at()
                .map(|d| format!("was due {}", short_date(d.date())))
                .unwrap_or_default();
            ui::row(t, i + 1 == n)
                .child(ui::ui_icon("alert", 15., red))
                .child(open_title(
                    id,
                    &a.title,
                    format!("{code} · {}%", a.weight),
                    t,
                    cx,
                ))
                .child(div().text_size(px(11.5)).text_color(red).child(was))
                .child(
                    ui::button(
                        ("submit", u64::try_from(id).unwrap_or_default()),
                        None,
                        "Mark submitted",
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(e) = courses::set_status(&db(cx), id, "submitted") {
                            this.problem = Some(e.into());
                        }
                        this.reload(cx);
                    })),
                )
        }))
    }

    fn ranked(&self, t: &BagelTheme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let n = self.list.ranked.len();
        let mut p = ui::panel(t);
        if n == 0 {
            p = p.child(ui::row(t, true).child(ui::muted(
                "Nothing pending in this term. Add assessments on a course page.",
                t,
            )));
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
                    format!("{code} · {} · {}%", ui::kind_word(&a.kind), a.weight),
                    t,
                    cx,
                ))
                .child(ui::tag(days_left(due, self.now), None, t))
                .child(
                    div()
                        .w(px(86.))
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(t.mute)
                        .child(short_date(due.date())),
                )
        }))
    }

    // percentages fit an f32 exactly enough for a 6 px bar
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn grades(&self, t: &BagelTheme) -> impl IntoElement + use<> {
        let mut p = ui::panel(t).p(px(12.)).gap(px(10.));
        let marked: Vec<_> = self
            .grades
            .iter()
            .filter_map(|(c, s)| s.map(|s| (c, s)))
            .collect();
        if marked.is_empty() {
            p = p.child(ui::muted(
                "No marks yet. Enter a score on an assessment to see it here.",
                t,
            ));
        }
        for (c, so_far) in marked {
            let (k, _) = t.hue(hue_of(c.hue.as_deref()));
            let of = c.target.map(|tg| format!(" of {tg}")).unwrap_or_default();
            let bar = div()
                .relative()
                .w_full()
                .h(px(6.))
                .rounded(px(3.))
                .bg(t.subtle)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative((so_far / 100.0).clamp(0.0, 1.0) as f32))
                        .rounded(px(3.))
                        .bg(k)
                        .opacity(0.8),
                )
                .when_some(c.target, |b, tg| {
                    b.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left(relative(tg as f32 / 100.0))
                            .w(px(2.))
                            .h(px(12.))
                            .rounded(px(1.))
                            .bg(t.text),
                    )
                });
            p = p.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(c.code.clone()),
                            )
                            .child(ui::muted(format!("{}{of}", percent(so_far)), t)),
                    )
                    .child(bar),
            );
        }
        if let Some((label, value)) = &self.gpa {
            p = p.child(
                div()
                    .flex()
                    .pt(px(9.))
                    .border_t_1()
                    .border_color(t.line)
                    .child(
                        div()
                            .flex_grow(1.)
                            .text_size(px(11.5))
                            .text_color(t.mute)
                            .child(label.clone()),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(value.clone())),
            );
        }
        p
    }
}

/// A clickable title and detail that opens the assessment.
fn open_title(
    id: i64,
    title: &str,
    detail: String,
    t: &BagelTheme,
    cx: &mut Context<Today>,
) -> impl IntoElement + use<> {
    div()
        .id(("open", u64::try_from(id).unwrap_or_default()))
        .flex_grow(1.)
        .min_w_0()
        .cursor_pointer()
        .child(ui::title_detail(title.to_owned(), detail, t))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(id)))))
}

impl Render for Today {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        // below this the two columns are too narrow for a title and its detail: stack them
        let narrow = window.viewport_size().width < px(1000.);
        let detail = self.term.as_ref().map_or_else(String::new, |term| {
            let week = term
                .starts
                .map(|s| (self.now.date() - s).num_days() / 7 + 1)
                .filter(|w| *w > 0);
            match week {
                Some(w) => format!("{} · {} · week {w}", term.year, term.name),
                None => format!("{} · {}", term.year, term.name),
            }
        });
        let head = heading(self.now.format("%A %-d %B").to_string(), detail, &t).child(
            ui::button("add", Some("plus"), "Add assessment", &t)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Courses)))),
        );
        let mut left = div().flex_1().min_w_0().flex().flex_col().gap(px(12.));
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
            .child(self.week_strip(&t))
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
            .when(self.courses.is_empty() && self.term.is_some(), |m| {
                m.child(
                    ui::panel(&t)
                        .p(px(16.))
                        .gap(px(10.))
                        .child(ui::muted("No courses in this term yet.", &t))
                        .child(div().flex().child(
                            ui::button("add-course", Some("plus"), "Add a course", &t).on_click(
                                cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Courses))),
                            ),
                        )),
                )
            })
            .into_any_element()
    }
}
