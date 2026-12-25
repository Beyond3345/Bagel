//! Courses, by year and term: GPA tiles, the newest year open, older years one row per term.

mod form;

use std::collections::HashSet;

use bagel_core::courses::{self, Course, Term};
use bagel_core::study;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::{heading, main_column, percent};
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui::{self, Problem, hue_of};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    None,
    Course(i64),
    Term,
    EditTerm(i64),
}

pub struct CoursesPage {
    current: Option<i64>,
    terms: Vec<(Term, Vec<Course>)>,
    so_far: std::collections::HashMap<i64, Option<f64>>,
    open: HashSet<i64>,
    form: Form,
    inputs: [Entity<InputState>; 6],
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for CoursesPage {}

impl CoursesPage {
    pub fn new(current: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inputs = [0; 6].map(|_| cx.new(|cx| InputState::new(window, cx)));
        let mut me = Self {
            current,
            terms: Vec::new(),
            so_far: std::collections::HashMap::new(),
            open: HashSet::new(),
            form: Form::None,
            inputs,
            problem: None,
            original: false,
        };
        me.load(cx);
        me
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let result = (|| -> bagel_core::Result<()> {
            self.terms = courses::terms(&conn)?
                .into_iter()
                .map(|t| Ok((courses::courses(&conn, t.id)?, t)))
                .map(|r: bagel_core::Result<_>| r.map(|(c, t)| (t, c)))
                .collect::<bagel_core::Result<_>>()?;
            for c in self.terms.iter().flat_map(|(_, c)| c) {
                self.so_far
                    .insert(c.id, courses::standing(&conn, c.id)?.so_far);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.problem = Some(e.into());
        }
    }

    fn fail(&mut self, e: impl Into<Problem>, cx: &mut Context<Self>) {
        self.problem = Some(e.into());
        cx.notify();
    }

    fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let conn = db(cx);
        let all: Vec<Course> = self.terms.iter().flat_map(|(_, c)| c.clone()).collect();
        let finished = all.iter().filter(|c| c.grade.is_some());
        let earned: u32 = finished.clone().map(|c| c.credits).sum();
        let in_progress: u32 = all
            .iter()
            .filter(|c| c.grade.is_none())
            .map(|c| c.credits)
            .sum();
        let current: Vec<Course> = self
            .terms
            .iter()
            .find(|(x, _)| Some(x.id) == self.current)
            .map_or_default(|(_, c)| c.clone());
        let show = |g: Option<(bagel_core::grades::Scale, bagel_core::grades::Gpa)>| {
            g.map_or("–".to_owned(), |(s, g)| {
                if s == bagel_core::grades::Scale::Wam {
                    percent(g.value)
                } else {
                    format!("{:.2}", g.value)
                }
            })
        };
        let cumulative = study::gpa(&conn, &all).ok().flatten();
        let projected = cumulative.as_ref().is_some_and(|(_, g)| g.projected);
        let word = match study::scale(&conn).ok().flatten() {
            Some(bagel_core::grades::Scale::Wam) => "WAM",
            _ => "GPA",
        };
        div()
            .flex()
            .gap(px(14.))
            .child(tile(
                format!("Cumulative {word}"),
                show(cumulative),
                if projected {
                    "includes marks so far"
                } else {
                    "from final grades"
                },
                t,
            ))
            .child(tile(
                "Credits earned".into(),
                earned.to_string(),
                &format!("{in_progress} more in progress"),
                t,
            ))
            .child(tile(
                "This term, projected".into(),
                show(study::gpa(&conn, &current).ok().flatten()),
                "from marks so far",
                t,
            ))
    }

    fn course_row(
        &self,
        c: &Course,
        last: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = c.id;
        let result = c.grade.as_ref().map_or_else(
            || {
                self.so_far
                    .get(&id)
                    .copied()
                    .flatten()
                    .map_or("not yet".into(), |p| format!("{} so far", percent(p)))
            },
            |g| format!("Final {g}"),
        );
        div()
            .id(("course", u64::try_from(id).unwrap_or_default()))
            .map(|d| ui::press(d, format!("{} {}", c.code, c.name), t))
            .cursor_pointer()
            .hover(|s| s.bg(t.subtle))
            .child(
                ui::row(t, last)
                    .py(px(6.))
                    .child(ui::badge(
                        c.icon.as_deref().unwrap_or("book"),
                        hue_of(c.hue.as_deref()),
                        24.,
                        t,
                    ))
                    .child(
                        div()
                            .w(px(104.))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(c.code.clone()),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .child(c.name.clone()),
                    )
                    .child(
                        div()
                            .w(px(62.))
                            .flex_none()
                            .text_size(px(11.5))
                            .text_color(t.mute)
                            .child(format!("{} credits", c.credits)),
                    )
                    .child(
                        div()
                            .w(px(96.))
                            .flex_none()
                            .flex()
                            .justify_end()
                            .child(result),
                    ),
            )
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Course(id)))))
    }

    fn term_block(
        &self,
        term: &Term,
        list: &[Course],
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = term.id;
        let credits: u32 = list.iter().map(|c| c.credits).sum();
        let dates = match (term.starts, term.ends) {
            (Some(s), Some(e)) => format!("{} to {} · ", s.format("%-d %b"), e.format("%-d %b %Y")),
            _ => String::new(),
        };
        let exams = term.exams.map_or_else(String::new, |(a, b)| {
            format!("exams {} to {} · ", a.format("%-d %b"), b.format("%-d %b"))
        });
        let count = if list.is_empty() {
            "no courses yet".into()
        } else {
            format!("{} courses · {credits} credits", list.len())
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(term.name.clone()),
            )
            .when(Some(id) == self.current, |h| {
                h.child(ui::tag("Current", Some(crate::theme::Hue::Blue), t))
            })
            .child(ui::muted(format!("{dates}{exams}{count}"), t))
            .child(div().flex_grow(1.))
            .child(
                ui::ghost(
                    ("edit-term", u64::try_from(id).unwrap_or_default()),
                    Some("pen"),
                    "Edit",
                    t,
                )
                .on_click(cx.listener(move |this, _, w, cx| this.edit_term(id, w, cx))),
            )
            .child(
                ui::ghost(
                    ("add-in", u64::try_from(id).unwrap_or_default()),
                    Some("plus"),
                    "Add course",
                    t,
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.open_form(
                        Form::Course(id),
                        ["CIVL2101", "Structural Analysis", "3", "80 or 4.0", "", ""],
                        w,
                        cx,
                    );
                })),
            );
        let n = list.len();
        let mut block = div().flex().flex_col().gap(px(8.)).child(head);
        if n > 0 {
            block = block.child(
                ui::panel(t).children(
                    list.iter()
                        .enumerate()
                        .map(|(i, c)| self.course_row(c, i + 1 == n, t, cx)),
                ),
            );
        }
        block
    }

    fn folded_term(
        term: &Term,
        list: &[Course],
        is_last: bool,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let id = term.id;
        let gpa = study::gpa(&db(cx), list)
            .ok()
            .flatten()
            .map_or_else(String::new, |(s, g)| {
                if s == bagel_core::grades::Scale::Wam {
                    format!("WAM {}", percent(g.value))
                } else {
                    format!("GPA {:.2}", g.value)
                }
            });
        let credits: u32 = list.iter().map(|c| c.credits).sum();
        div()
            .id(("fold", u64::try_from(id).unwrap_or_default()))
            .map(|d| ui::press(d, format!("{} {}", term.year, term.name), t))
            .cursor_pointer()
            .child(
                ui::row(t, is_last)
                    .py(px(7.))
                    .child(ui::ui_icon("chr", 15., t.faint))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(term.name.clone()),
                    )
                    .child(
                        ui::muted(format!("{} courses · {credits} credits", list.len()), t)
                            .flex_grow(1.),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(gpa)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open.insert(id);
                cx.notify();
            }))
    }
}

fn tile(label: String, value: String, detail: &str, t: &BagelTheme) -> Div {
    ui::panel(t)
        .flex_1()
        .px(px(12.))
        .py(px(9.))
        .child(ui::muted(label, t))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(ui::muted(detail.to_owned(), t))
}

impl Render for CoursesPage {
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.form != Form::None {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let current = self.current;
        let head = heading("Courses", "", &t)
            .flex_wrap()
            .child(
                ui::ghost("import", Some("folder"), "Import from the old app", &t)
                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            )
            .child(
                ui::ghost("timetable", Some("cal"), "Import timetable", &t)
                    .on_click(cx.listener(|_, _, _, cx| Self::import_timetable(cx))),
            )
            .child(
                ui::ghost("add-term", Some("plus"), "Add term", &t).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.open_form(
                            Form::Term,
                            [
                                "Year 2",
                                "Semester 1",
                                "2026-09-01",
                                "2026-12-22",
                                "optional",
                                "optional",
                            ],
                            w,
                            cx,
                        );
                    },
                )),
            )
            .when_some(current, |h, term| {
                h.child(
                    ui::button("add-course", Some("plus"), "Add course", &t).on_click(cx.listener(
                        move |this, _, w, cx| {
                            this.open_form(
                                Form::Course(term),
                                ["CIVL2101", "Structural Analysis", "3", "80 or 4.0", "", ""],
                                w,
                                cx,
                            );
                        },
                    )),
                )
            });
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        // years in order of their first term; the newest is open
        let mut years: Vec<(String, Vec<usize>)> = Vec::new();
        for (i, (term, _)) in self.terms.iter().enumerate() {
            match years.iter_mut().find(|(y, _)| *y == term.year) {
                Some((_, v)) => v.push(i),
                None => years.push((term.year.clone(), vec![i])),
            }
        }
        let newest = years.len().saturating_sub(1);
        let mut col = main_column()
            .gap(px(10.))
            .id("courses")
            .overflow_y_scroll()
            .child(head)
            .when(self.form != Form::None, |c| c.child(self.form_view(&t, cx)))
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("courses-err", p, self.original, &t, toggle))
            })
            .child(self.tiles(&t, cx));
        for (y, (year, idx)) in years.iter().enumerate().rev() {
            let list: Vec<Course> = idx.iter().flat_map(|&i| self.terms[i].1.clone()).collect();
            if y == newest {
                col = col.child(ui::label(year.clone(), &t));
                for &i in idx {
                    let (term, list) = &self.terms[i];
                    col = col.child(self.term_block(term, list, &t, cx));
                }
            } else {
                let credits: u32 = list.iter().map(|c| c.credits).sum();
                let gpa = study::gpa(&db(cx), &list)
                    .ok()
                    .flatten()
                    .map_or_else(String::new, |(_, g)| format!(" · GPA {:.2}", g.value));
                col = col.child(ui::label(format!("{year}{gpa} · {credits} credits"), &t));
                let n = idx.len();
                let mut folded = ui::panel(&t);
                for (k, &i) in idx.iter().enumerate() {
                    let (term, list) = &self.terms[i];
                    if self.open.contains(&term.id) {
                        folded = folded
                            .child(div().p(px(10.)).child(self.term_block(term, list, &t, cx)));
                    } else {
                        folded = folded.child(Self::folded_term(term, list, k + 1 == n, &t, cx));
                    }
                }
                col = col.child(folded);
            }
        }
        col.into_any_element()
    }
}
