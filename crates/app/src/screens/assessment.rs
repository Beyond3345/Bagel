//! One assessment: its course and due date, steps, mark, and (from Phase 2) working files and
//! references.

mod edit;
mod mark;

use std::rc::Rc;

use bagel_core::courses::{self, Assessment, Course};
use bagel_core::links::{self, Link, Owner};
use bagel_core::steps::{self, Step};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use super::files::sheet::{LinkSheet, SheetClosed};
use super::files::{EditLink, Refresh, Say, add_row, link_row};
use super::{days_left, main_column, percent};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

pub struct AssessmentPage {
    a: Option<Assessment>,
    course: Option<Course>,
    steps: Vec<Step>,
    links: Vec<Link>,
    sheet: Option<(Entity<LinkSheet>, gpui_kit::Subscription)>,
    new_step: Entity<InputState>,
    score: Entity<InputState>,
    edit: Option<[Entity<InputState>; 4]>,
    problem: Option<Problem>,
    original: bool,
    _subs: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<Nav> for AssessmentPage {}

impl AssessmentPage {
    pub fn new(id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let new_step =
            cx.new(|cx| InputState::new(window, cx).placeholder("Add a step and press Return"));
        let score = cx.new(|cx| InputState::new(window, cx).placeholder("Score"));
        let subs = vec![
            cx.subscribe_in(
                &new_step,
                window,
                |this, input, e: &InputEvent, window, cx| {
                    if matches!(e, InputEvent::PressEnter { .. }) {
                        let text = input.read(cx).value();
                        let r = this
                            .a
                            .as_ref()
                            .map_or(Ok(0), |a| steps::add_step(&db(cx), a.id, &text));
                        if r.is_ok() {
                            input.update(cx, |s, cx| s.set_value("", window, cx));
                        }
                        this.done(r.map(|_| ()), cx);
                    }
                },
            ),
            cx.subscribe_in(&score, window, |this, _, e: &InputEvent, _, cx| match e {
                InputEvent::PressEnter { .. } => this.save_score(cx),
                _ => cx.notify(),
            }),
        ];
        let mut me = Self {
            a: None,
            course: None,
            steps: Vec::new(),
            links: Vec::new(),
            sheet: None,
            new_step,
            score,
            edit: None,
            problem: None,
            original: false,
            _subs: subs,
        };
        me.load(id, cx);
        me
    }

    fn load(&mut self, id: i64, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            let a = courses::assessment(&conn, id)?;
            self.course = Some(courses::course(&conn, a.course_id)?);
            self.steps = steps::steps(&conn, id)?;
            self.links = links::assessment_links(&conn, id)?;
            self.a = Some(a);
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
    }

    fn done(&mut self, r: bagel_core::Result<()>, cx: &mut Context<Self>) {
        match r {
            Ok(()) => {
                self.problem = None;
                if let Some(id) = self.a.as_ref().map(|a| a.id) {
                    self.load(id, cx);
                }
                cx.emit(Nav::Changed);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn set_status(&mut self, status: &'static str, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let r = courses::set_status(&db(cx), id, status);
        self.done(r, cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        match courses::remove_assessment(&db(cx), a.id) {
            Ok(()) => {
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Course(a.course_id)));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// Opens the link sheet: a new link, or the naming step for `editing`.
    fn open_sheet(&mut self, editing: Option<&Link>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = &self.a else { return };
        let (owner, title) = (Owner::Assessment(a.id), a.title.clone());
        let sheet = cx.new(|cx| {
            let s = LinkSheet::new(owner, &title, window, cx);
            match editing {
                Some(l) => s.editing(l, window, cx),
                None => s,
            }
        });
        let sub = cx.subscribe(&sheet, |this, _, e: &SheetClosed, cx| {
            this.sheet = None;
            if e.0 {
                this.done(Ok(()), cx);
            }
            cx.notify();
        });
        self.sheet = Some((sheet, sub));
        cx.notify();
    }

    fn files_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let refresh: Refresh = {
            let me = me.clone();
            Rc::new(move |cx| me.update(cx, |this, cx| this.done(Ok(()), cx)))
        };
        let say: Say = {
            let me = me.clone();
            Rc::new(move |text, cx| me.update(cx, |_, cx| cx.emit(Nav::Say(text.into()))))
        };
        let edit: EditLink = Rc::new(move |l, window, cx| {
            me.update(cx, |this, cx| this.open_sheet(Some(l), window, cx));
        });
        let mut p = ui::panel(t);
        for l in &self.links {
            p = p.child(link_row(
                l,
                false,
                t,
                refresh.clone(),
                say.clone(),
                edit.clone(),
            ));
        }
        p.child(
            add_row("+ Link a Spectrum project, folder or file", t)
                .on_click(cx.listener(|this, _, window, cx| this.open_sheet(None, window, cx))),
        )
    }

    fn steps_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (green, _) = t.hue(Hue::Emerald);
        let mut p = ui::panel(t);
        for s in &self.steps {
            let (id, done) = (s.id, s.done);
            p = p.child(
                ui::row(t, false)
                    .child(
                        div()
                            .id(("step", u64::try_from(id).unwrap_or_default()))
                            .cursor_pointer()
                            .child(ui::ui_icon(
                                if done { "boxc" } else { "box" },
                                15.,
                                if done { green } else { t.faint },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let r = steps::set_done(&db(cx), id, !done);
                                this.done(r, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .when(done, |d| d.text_color(t.mute))
                            .child(s.text.clone()),
                    )
                    .child(
                        ui::ghost(
                            ("del-step", u64::try_from(id).unwrap_or_default()),
                            None,
                            "Remove",
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let r = steps::remove_step(&db(cx), id);
                            this.done(r, cx);
                        })),
                    ),
            );
        }
        p.child(
            ui::row(t, true)
                .child(ui::ui_icon("plus", 15., t.faint))
                .child(
                    div()
                        .flex_grow(1.)
                        .child(Input::new(&self.new_step).appearance(false)),
                ),
        )
    }
}

fn trim(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

impl Render for AssessmentPage {
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // below this the two columns are too narrow: stack them
        let narrow = window.viewport_size().width < px(1000.);
        let t = ui::theme(cx);
        let (Some(a), Some(c)) = (self.a.clone(), self.course.clone()) else {
            return main_column()
                .child(ui::muted("This assessment no longer exists.", &t))
                .into_any_element();
        };
        let hue = hue_of(c.hue.as_deref());
        let now = chrono::Local::now().naive_local();
        let action: AnyElement = match a.status.as_str() {
            "pending" => ui::button("submit", Some("check"), "Mark submitted", &t)
                .on_click(cx.listener(|this, _, _, cx| this.set_status("submitted", cx)))
                .into_any_element(),
            "submitted" => ui::ghost("unsubmit", None, "Mark not submitted", &t)
                .on_click(cx.listener(|this, _, _, cx| this.set_status("pending", cx)))
                .into_any_element(),
            _ => div().into_any_element(),
        };
        let course_id = c.id;
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(ui::badge(ui::kind_icon(&a.kind), hue, 36., &t))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(
                        format!("{} · {}% of {}", ui::kind_word(&a.kind), a.weight, c.name),
                        &t,
                    )),
            )
            .child(div().flex_grow(1.))
            .child(
                ui::ghost("edit", None, "Edit", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_edit(w, cx))),
            )
            .child(action);
        let (status, status_hue) = match a.status.as_str() {
            "graded" => ("Graded", Some(Hue::Emerald)),
            "submitted" => ("Submitted", Some(Hue::Purple)),
            _ => ("Pending", Some(Hue::Blue)),
        };
        let due = a.due_at();
        let tags = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                div()
                    .id("course-tag")
                    .cursor_pointer()
                    .child(ui::tag(c.code.clone(), Some(hue), &t))
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Course(course_id)))),
                    ),
            )
            .when_some(due, |d, due| {
                d.child(ui::tag(
                    due.format("%a %-d %b, %H:%M").to_string(),
                    None,
                    &t,
                ))
            })
            .when_some(
                due.filter(|d| *d >= now && a.status == "pending"),
                |d, due| {
                    d.child(ui::tag(
                        format!("{} left", days_left(due, now))
                            .replace("Today left", "Due today")
                            .replace("Tomorrow left", "Due tomorrow"),
                        None,
                        &t,
                    ))
                },
            )
            .when(due.is_some_and(|d| d < now) && a.status == "pending", |d| {
                d.child(ui::tag("Overdue", Some(Hue::Red), &t))
            })
            .child(ui::tag(status, status_hue, &t));
        let done = self.steps.iter().filter(|s| s.done).count();
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(ui::label(
                format!("Working files · {}", self.links.len()),
                &t,
            ))
            .child(self.files_panel(&t, cx))
            .child(ui::label(
                format!("Steps · {done} of {} done", self.steps.len()),
                &t,
            ))
            .child(self.steps_panel(&t, cx));
        let right = div()
            .when(!narrow, |r| r.w(gpui_kit::relative(0.45)).flex_none())
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(ui::label("Mark", &t))
            .child(self.mark_panel(&a, &c, &t, cx));
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let edit = self.edit.clone();
        let sheet = self.sheet.as_ref().map(|(s, _)| s.clone());
        let page = main_column()
            .id("assessment")
            .overflow_y_scroll()
            .child(head)
            .when_some(edit, |m, e| m.child(Self::edit_panel(&e, &t, cx)))
            .child(tags)
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("a-err", p, self.original, &t, toggle))
            })
            .child(
                div()
                    .flex()
                    .when(narrow, |d| d.flex_col().items_stretch())
                    .when(!narrow, Styled::items_start)
                    .gap(px(14.))
                    .child(left)
                    .child(right),
            );
        div()
            .relative()
            .size_full()
            .child(page)
            .when_some(sheet, gpui_kit::ParentElement::child)
            .into_any_element()
    }
}
