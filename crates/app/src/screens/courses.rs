//! Courses, by year and term: GPA tiles, the newest year open, older years one row per term.

mod form;

use std::collections::HashSet;

use bagel_core::courses::{self, Course, Term};
use bagel_core::{grades, study};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{count, final_words, heading, main_column, percent};
use crate::shell::{Nav, Page, Route, db};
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
    scroll: ScrollHandle,
    original: bool,
    unsaved: crate::form::Unsaved,
}

impl EventEmitter<Nav> for CoursesPage {}

impl Page for CoursesPage {
    fn read_again(&mut self, term: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.load(cx);
        cx.notify();
        term == self.current
    }
}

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
            scroll: ScrollHandle::new(),
            original: false,
            unsaved: crate::form::Unsaved::default(),
        };
        me.load(cx);
        super::cv::guard(cx, Self::leaving);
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
        // the page's children: the header, the form when open, the problem
        self.scroll
            .scroll_to_item(1 + usize::from(self.form != Form::None));
        cx.notify();
    }

    fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let conn = db(cx);
        let all: Vec<Course> = self.terms.iter().flat_map(|(_, c)| c.clone()).collect();
        let (credits, earned) = grades::credits(&conn, &all).unwrap_or_default();
        let in_progress =
            grades::total(all.iter().filter(|c| c.grade.is_none()).map(|c| c.credits));
        let current: Vec<Course> = self
            .terms
            .iter()
            .find(|(x, _)| Some(x.id) == self.current)
            .map_or_default(|(_, c)| c.clone());
        let show = |g: Option<(grades::Scale, grades::Gpa)>| {
            g.map_or("–".to_owned(), |(s, g)| average(s, &g))
        };
        let cumulative = study::gpa(&conn, &all).ok().flatten();
        let projected = cumulative.as_ref().is_some_and(|(_, g)| g.projected);
        let word = study::scale(&conn)
            .ok()
            .flatten()
            .map_or("GPA", grades::Scale::word);
        let from = if projected {
            "includes marks so far"
        } else {
            "from final grades"
        };
        // a grade entered under another grading system: say so, or the average is silently wrong
        let left_out = grades::left_out(&conn, &all).unwrap_or_default();
        let from = match left_out.as_slice() {
            [] => from.to_owned(),
            [one] => format!("{from}, without {one}: its final grade isn't in this scale"),
            [one, two] => {
                format!("{from}, without {one} and {two}: their final grades aren't in this scale")
            }
            [one, two, more @ ..] => format!(
                "{from}, without {one}, {two} and {} more: their final grades aren't in this scale",
                more.len()
            ),
        };
        div()
            .flex()
            .gap(px(14.))
            .child(tile(
                format!("Cumulative {word}"),
                show(cumulative),
                &from,
                t,
            ))
            .child(tile(
                if earned {
                    "Credits earned"
                } else {
                    "Credits taken"
                }
                .into(),
                credits.to_string(),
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
            |g| final_words(g),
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
                            .w(px(74.))
                            .flex_none()
                            .text_size(px(11.5))
                            .text_color(t.mute)
                            .child(super::credits(c.credits)),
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
        let credits = grades::total(list.iter().map(|c| c.credits));
        let mut facts = Vec::new();
        if let (Some(s), Some(e)) = (term.starts, term.ends) {
            facts.push(format!(
                "{} to {}",
                s.format("%-d %b"),
                e.format("%-d %b %Y")
            ));
        }
        if let Some((a, b)) = term.exams {
            facts.push(format!(
                "exams {} to {}",
                a.format("%-d %b"),
                b.format("%-d %b")
            ));
        }
        if list.is_empty() {
            facts.push("no courses yet".into());
        } else {
            facts.extend([count(list.len(), "course"), super::credits(credits)]);
        }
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
            .child(facts_line(facts, t))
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
                    this.add_course(id, w, cx);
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
                format!("{} {}", s.word(), average(s, &g))
            });
        let credits = grades::total(list.iter().map(|c| c.credits));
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
                        ui::muted(
                            format!(
                                "{} · {}",
                                count(list.len(), "course"),
                                super::credits(credits)
                            ),
                            t,
                        )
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

/// Facts with a dot between them. In a narrow window the line breaks between two, never inside one.
fn facts_line(facts: Vec<String>, t: &BagelTheme) -> Div {
    let last = facts.len().saturating_sub(1);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_wrap()
        .gap_x(px(4.))
        .children(facts.into_iter().enumerate().map(|(i, fact)| {
            let dot = if i < last { " ·" } else { "" };
            ui::muted(format!("{fact}{dot}"), t).whitespace_nowrap()
        }))
}

/// An average as its scale writes it: "72.7%" for WAM, "3.65" for a GPA.
pub(super) fn average(scale: grades::Scale, g: &grades::Gpa) -> String {
    if scale == grades::Scale::Wam {
        percent(g.value)
    } else {
        format!("{:.2}", g.value)
    }
}

fn tile(label: String, value: String, detail: &str, t: &BagelTheme) -> Div {
    ui::panel(t)
        .flex_1()
        .min_w_0() // or a long detail widens the tile instead of wrapping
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
                    .on_click(cx.listener(|this, _, w, cx| this.import(w, cx))),
            )
            .child(
                ui::ghost("timetable", Some("cal"), "Import timetable", &t)
                    .on_click(cx.listener(|_, _, w, cx| Self::import_timetable(w, cx))),
            )
            .child(
                ui::ghost("add-term", Some("plus"), "Add term", &t).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.open_form(
                            Form::Term,
                            [
                                "e.g. Year 2",
                                "e.g. Semester 1",
                                "YYYY-MM-DD",
                                "YYYY-MM-DD",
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
                            this.add_course(term, w, cx);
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
        let terms: Vec<_> = self.terms.iter().map(|(t, _)| t.clone()).collect();
        let latest = courses::latest_year(&terms);
        let newest = years.iter().position(|(y, _)| Some(y.as_str()) == latest);
        let mut col = main_column()
            .gap(px(10.))
            .id("courses")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .child(head)
            .when(self.form != Form::None, |c| c.child(self.form_view(&t, cx)))
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("courses-err", p, self.original, &t, toggle))
            })
            .child(self.tiles(&t, cx));
        for (y, (year, idx)) in years.iter().enumerate().rev() {
            let list: Vec<Course> = idx.iter().flat_map(|&i| self.terms[i].1.clone()).collect();
            if Some(y) == newest {
                col = col.child(ui::label(year.clone(), &t));
                for &i in idx {
                    let (term, list) = &self.terms[i];
                    col = col.child(self.term_block(term, list, &t, cx));
                }
            } else {
                let credits = grades::total(list.iter().map(|c| c.credits));
                let gpa = study::gpa(&db(cx), &list)
                    .ok()
                    .flatten()
                    .map_or_else(String::new, |(s, g)| {
                        format!(" · {} {}", s.word(), average(s, &g))
                    });
                col = col.child(ui::label(
                    format!("{year}{gpa} · {}", super::credits(credits)),
                    &t,
                ));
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
