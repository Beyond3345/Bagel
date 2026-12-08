//! Courses, by year and term: GPA tiles, the newest year open, older years one row per term.

use std::collections::HashSet;

use bagel_core::courses::{self, Course, CourseInput, Term};
use bagel_core::{Error, import, study};
use chrono::NaiveDate;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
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
}

pub struct CoursesPage {
    current: Option<i64>,
    terms: Vec<(Term, Vec<Course>)>,
    so_far: std::collections::HashMap<i64, Option<f64>>,
    open: HashSet<i64>,
    form: Form,
    inputs: [Entity<InputState>; 4],
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for CoursesPage {}

impl CoursesPage {
    pub fn new(current: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inputs = [0, 1, 2, 3].map(|_| cx.new(|cx| InputState::new(window, cx)));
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

    fn open_form(
        &mut self,
        form: Form,
        placeholders: [&'static str; 4],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form = form;
        self.problem = None;
        for (input, ph) in self.inputs.iter().zip(placeholders) {
            input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder(ph, window, cx);
            });
        }
        cx.notify();
    }

    fn values(&self, cx: &Context<Self>) -> [String; 4] {
        self.inputs
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned())
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let v = self.values(cx);
        let result = match self.form {
            Form::None => return,
            Form::Course(term) => course_input(&v[0], &v[1], &v[2], &v[3])
                .and_then(|input| courses::add_course(&conn, term, &input))
                .map(|_| ()),
            Form::Term => date(&v[2])
                .and_then(|s| Ok((s, date(&v[3])?)))
                .and_then(|(s, e)| courses::add_term(&conn, &v[0], &v[1], s, e))
                .map(|_| ()),
        };
        match result {
            Ok(()) => {
                self.form = Form::None;
                self.problem = None;
                self.load(cx);
                cx.emit(Nav::Changed);
                cx.notify();
            }
            Err(e) => self.fail(e, cx),
        }
    }

    fn import(&mut self, cx: &mut Context<Self>) {
        let Some(term) = self.current else {
            return self.fail(
                Error::Rule(
                    "Choose a term first: imported courses go into the current term.".into(),
                ),
                cx,
            );
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dirs))) = paths.await else {
                return;
            };
            let Some(dir) = dirs.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                match import::legacy(&db(cx), &dir, term) {
                    Ok(r) => {
                        let text = format!(
                            "Imported {} courses and {} assessments; skipped {}.",
                            r.courses,
                            r.assessments,
                            r.skipped.len()
                        );
                        cx.emit(Nav::Say(text.into()));
                        this.load(cx);
                        cx.emit(Nav::Changed);
                    }
                    Err(e) => this.problem = Some(e.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn form_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (title, names): (String, [&str; 4]) = match self.form {
            Form::None => return div(),
            Form::Course(term) => {
                let name = self
                    .terms
                    .iter()
                    .find(|(x, _)| x.id == term)
                    .map(|(x, _)| format!("{} · {}", x.year, x.name))
                    .unwrap_or_default();
                (
                    format!("New course in {name}"),
                    ["Code", "Name", "Credits", "Target %"],
                )
            }
            Form::Term => (
                "New term".into(),
                ["Year", "Name", "Starts (YYYY-MM-DD)", "Ends (YYYY-MM-DD)"],
            ),
        };
        let widths = [120., 0., 90., 90.];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_end()
                    .children(self.inputs.iter().zip(names).zip(widths).map(
                        |((input, name), w)| {
                            let f = ui::field(name, Input::new(input), t);
                            if w > 0. {
                                f.w(px(w)).flex_none()
                            } else {
                                f.flex_grow(1.)
                            }
                        },
                    ))
                    .child(
                        ui::button("save", None, "Add", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(ui::ghost("cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = Form::None;
                            this.problem = None;
                            cx.notify();
                        },
                    ))),
            )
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
            .map(|(_, c)| c.clone())
            .unwrap_or_default();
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
        let word = match study::study(&conn).ok().flatten() {
            Some(s) if s.scale == bagel_core::grades::Scale::Wam => "WAM",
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
            .child(ui::muted(format!("{dates}{count}"), t))
            .child(div().flex_grow(1.))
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
                        ["CIVL2101", "Structural Analysis", "3", "80"],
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

fn date(s: &str) -> bagel_core::Result<Option<NaiveDate>> {
    if s.is_empty() {
        return Ok(None);
    }
    bagel_core::dates::parse_due(s).map(|d| NaiveDate::parse_from_str(&d[..10], "%Y-%m-%d").ok())
}

fn course_input(
    code: &str,
    name: &str,
    credits: &str,
    target: &str,
) -> bagel_core::Result<CourseInput> {
    let credits = credits
        .parse::<u32>()
        .ok()
        .filter(|c| *c > 0)
        .ok_or_else(|| {
            Error::Rule("Credits must be a whole number above 0, for example 3.".into())
        })?;
    let target = if target.is_empty() {
        None
    } else {
        Some(
            target
                .trim_end_matches('%')
                .parse::<u32>()
                .ok()
                .filter(|t| *t <= 100)
                .ok_or_else(|| {
                    Error::Rule(
                        "The target is a percentage from 0 to 100, or leave it empty.".into(),
                    )
                })?,
        )
    };
    let icon = bagel_core::icons::suggest(name).into_iter().next();
    let hue = icon.as_deref().and_then(bagel_core::icons::hue_of);
    Ok(CourseInput {
        code: code.into(),
        name: name.into(),
        credits,
        target,
        icon,
        hue,
    })
}

impl Render for CoursesPage {
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let current = self.current;
        let head = heading("Courses", "", &t)
            .child(
                ui::ghost("import", Some("folder"), "Import from the old app", &t)
                    .on_click(cx.listener(|this, _, _, cx| this.import(cx))),
            )
            .child(
                ui::ghost("add-term", Some("plus"), "Add term", &t).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.open_form(
                            Form::Term,
                            ["Year 2", "Semester 1", "2026-09-01", "2026-12-22"],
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
                                ["CIVL2101", "Structural Analysis", "3", "80"],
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
