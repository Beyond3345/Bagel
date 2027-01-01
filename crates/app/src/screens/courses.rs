//! Courses, by year and term: GPA tiles, the newest year open, older years one row per term.

mod deadlines;
mod finals;
mod form;
mod list;
mod more;
#[cfg(test)]
mod tests;
mod timetable;

use std::collections::HashSet;
use std::fmt::Write as _;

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
    /// The final grades of a term.
    Grades(i64),
    /// The deadlines found in a calendar file.
    Deadlines,
}

pub struct CoursesPage {
    /// The term chosen in the sidebar; while that is the calendar's own, `load` follows it.
    current: Option<i64>,
    follows: bool,
    terms: Vec<(Term, Vec<Course>)>,
    so_far: std::collections::HashMap<i64, Option<f64>>,
    open: HashSet<i64>,
    form: Form,
    inputs: [Entity<InputState>; 6],
    /// The courses in the final-grades form, each with its field.
    /// The edited term's folder, when Bagel organises the University folder.
    folder: Option<Entity<InputState>>,
    finals: Vec<(Course, Entity<InputState>)>,
    /// The deadlines in the open calendar file.
    dues: Vec<deadlines::Found>,
    /// The row of rarer actions is open.
    more: bool,
    /// The course the open form added last.
    added: Option<(i64, String)>,
    problem: Option<Problem>,
    scroll: ScrollHandle,
    original: bool,
    unsaved: crate::form::Unsaved,
    /// A timetable file chosen while there is a timetable, waiting for the answer.
    timetable: Option<std::path::PathBuf>,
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
            follows: current.is_none(),
            terms: Vec::new(),
            so_far: std::collections::HashMap::new(),
            open: HashSet::new(),
            form: Form::None,
            inputs,
            folder: None,
            finals: Vec::new(),
            dues: Vec::new(),
            more: false,
            added: None,
            problem: None,
            scroll: ScrollHandle::new(),
            original: false,
            unsaved: crate::form::Unsaved::default(),
            timetable: None,
        };
        me.load(cx);
        me.follows = me.current == me.default_term();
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
            let known = self.terms.iter().any(|(t, _)| Some(t.id) == self.current);
            if self.follows || !known {
                self.current = self.default_term();
                self.follows = true;
            }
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

    /// The term Bagel shows by itself, as `Shell::reload` finds it.
    fn default_term(&self) -> Option<i64> {
        let terms: Vec<Term> = self.terms.iter().map(|(t, _)| t.clone()).collect();
        courses::default_term(&terms, chrono::Local::now().date_naive())
    }

    fn fail(&mut self, e: impl Into<Problem>, cx: &mut Context<Self>) {
        crate::form::stay(cx);
        self.problem = Some(e.into());
        // the page's children: the header, the form when open, the problem
        self.scroll
            .scroll_to_item(1 + usize::from(self.form != Form::None));
        cx.notify();
    }

    fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        self.read_tiles(t, cx).unwrap_or_else(|e| {
            ui::muted(
                format!("Your credits and averages couldn't be read. {e}"),
                t,
            )
            .text_color(t.hue(crate::theme::Hue::Red).0)
        })
    }

    fn read_tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> bagel_core::Result<Div> {
        let conn = db(cx);
        let all: Vec<Course> = self.terms.iter().flat_map(|(_, c)| c.clone()).collect();
        let (credits, earned) = grades::credits(&conn, &all)?;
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
        let cumulative = study::cumulative(&conn, &all)?;
        let projected = cumulative.as_ref().is_some_and(|(_, g)| g.projected);
        let this_term = study::gpa(&conn, &current)?;
        let estimate = this_term.as_ref().is_none_or(|(_, g)| g.projected);
        let word = study::scale(&conn)?.map_or("GPA", grades::Scale::word);
        let mut from = if projected {
            "includes marks so far"
        } else {
            "from final grades"
        }
        .to_owned();
        if let Some(b) = study::before(&conn)? {
            let word = if b.counts { "with" } else { "without" };
            let _ = write!(from, ", {word} {} before Bagel", super::credits(b.credits));
        }
        match study::retakes(&conn)? {
            study::Retakes::All => {}
            study::Retakes::Latest => from += ", the latest attempt at a repeated course",
            study::Retakes::Best => from += ", the best attempt at a repeated course",
        }
        // a grade entered under another grading system: say so, or the average is silently wrong
        let left_out = grades::left_out(&conn, &all)?;
        let from = match left_out.as_slice() {
            [] => from,
            [one] => format!("{from}, without {one}: its final grade isn't in this scale"),
            [one, two] => {
                format!("{from}, without {one} and {two}: their final grades aren't in this scale")
            }
            [one, two, more @ ..] => format!(
                "{from}, without {one}, {two} and {} more: their final grades aren't in this scale",
                more.len()
            ),
        };
        Ok(div()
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
                if estimate {
                    "This term, projected"
                } else {
                    "This term"
                }
                .into(),
                show(this_term),
                if estimate {
                    "from marks so far"
                } else {
                    "from final grades"
                },
                t,
            )))
    }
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.form != Form::None {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let current = self.current;
        let head = heading("Courses", "", &t)
            .flex_wrap()
            .child(
                ui::ghost("more", Some("chd"), "More", &t)
                    .aria_expanded(self.more)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.more = !this.more;
                        cx.notify();
                    })),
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
        // years in order of their first term; the newest is open, and the one with the current term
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
            .child(
                head.when(self.more, |h| h.child(Self::more_row(&t, cx)))
                    .children(self.timetable_question(&t, cx)),
            )
            .when(self.form != Form::None, |c| {
                c.child(self.form_view(&t, window, cx))
            })
            .when_some(self.problem.as_ref(), |c, p| {
                c.child(ui::error_box("courses-err", p, self.original, &t, toggle))
            })
            .child(self.tiles(&t, cx));
        for (y, (year, idx)) in years.iter().enumerate().rev() {
            let list: Vec<Course> = idx.iter().flat_map(|&i| self.terms[i].1.clone()).collect();
            let is_current = |i: &usize| Some(self.terms[*i].0.id) == self.current;
            if Some(y) == newest || idx.iter().any(is_current) {
                col = col.child(ui::label(year.clone(), &t));
                for &i in idx {
                    let (term, list) = &self.terms[i];
                    col = col.child(self.term_block(term, list, false, &t, cx));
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
                        folded = folded.child(
                            div()
                                .p(px(10.))
                                .child(self.term_block(term, list, true, &t, cx)),
                        );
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
