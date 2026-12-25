//! One assessment: its course and due date, steps, mark, and (from Phase 2) working files and
//! references.

mod edit;
pub mod handin;
mod mark;
mod refs;

use bagel_core::courses::{self, Assessment, Course};
use bagel_core::links::{self, Link, Owner};
use bagel_core::steps::{self, Step};
use gpui_kit::base::{InteractiveElementExt as _, ScrollBounce};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};

use super::files::{self, HasFiles, sheet::LinkSheet};
use super::{days_left, main_column, percent};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

pub struct AssessmentPage {
    a: Option<Assessment>,
    course: Option<Course>,
    steps: Vec<Step>,
    links: Vec<Link>,
    refs: Vec<(bagel_core::library::Item, bagel_core::library::Use)>,
    bib: Option<refs::Bib>,
    ref_sheet: Option<(Entity<refs::RefSheet>, gpui_kit::Subscription)>,
    sheet: Option<(Entity<LinkSheet>, gpui_kit::Subscription)>,
    new_step: Entity<InputState>,
    score: Entity<InputState>,
    edit: Option<[Entity<InputState>; 5]>,
    edit_cal: Option<crate::calendar::CalendarState>,
    /// What was just acted on pops once: the status (the header badge) or a step.
    pulse_status: bool,
    pulse_step: Option<i64>,
    /// A project deadline's importance while editing, an index into `next::IMPORTANCE`.
    importance: usize,
    handin: handin::State,
    /// Remove was clicked: asking before it goes.
    confirm_remove: bool,
    problem: Option<Problem>,
    scroll: ScrollHandle,
    original: bool,
    _subs: Vec<gpui_kit::Subscription>,
}

impl EventEmitter<Nav> for AssessmentPage {}

impl HasFiles for AssessmentPage {
    fn owner(&self) -> Option<(Owner, String)> {
        self.a
            .as_ref()
            .map(|a| (Owner::Assessment(a.id), a.title.clone()))
    }
    fn sheet(&mut self) -> &mut Option<(Entity<LinkSheet>, gpui_kit::Subscription)> {
        &mut self.sheet
    }
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.done(Ok(()), cx);
    }
}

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
            refs: Vec::new(),
            bib: None,
            ref_sheet: None,
            sheet: None,
            new_step,
            score,
            edit: None,
            edit_cal: None,
            pulse_status: false,
            pulse_step: None,
            importance: 1,
            handin: handin::State::default(),
            confirm_remove: false,
            problem: None,
            scroll: ScrollHandle::new(),
            original: false,
            _subs: subs,
        };
        me.load(id, cx);
        me.resume_handin(window, cx);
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
            self.handin.load(id, cx)?;
            // last: a .bib that can't be read is a problem on the page, not a missing page
            self.sync(id, cx)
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
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    /// Shows a problem and scrolls to it: at the top of the open hand-in panel, else under the
    /// tags.
    fn fail(&mut self, e: impl Into<Problem>, cx: &mut Context<Self>) {
        self.problem = Some(e.into());
        // the page's children: the header, the edit panel when open, then the hand-in panel or
        // the tags, the handed-in line and the problem
        let panel = 1 + usize::from(self.edit.is_some());
        self.scroll.scroll_to_item(if self.handin.panel.is_some() {
            panel
        } else {
            let line = self.handed_line(&ui::theme(cx)).is_some();
            panel + 1 + usize::from(line)
        });
        cx.notify();
    }

    fn set_status(&mut self, status: &'static str, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let r = handin::set_status(id, status, cx);
        if r.is_ok() {
            self.handin.panel = None;
        }
        self.pulse_status = true;
        self.done(r, cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        match courses::remove_assessment(&db(cx), a.id) {
            Ok(()) => {
                handin::forget(a.id, cx);
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Course(a.course_id)));
            }
            Err(e) => self.fail(e, cx),
        }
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
                            .p(px(6.))
                            .m(px(-6.))
                            .child({
                                let icon = ui::ui_icon(
                                    if done { "boxc" } else { "box" },
                                    15.,
                                    if done { green } else { t.faint },
                                );
                                if self.pulse_step == Some(id) {
                                    let key = format!("pop-step-{id}-{done}");
                                    crate::motion::pop(icon, gpui_kit::SharedString::from(key))
                                        .into_any_element()
                                } else {
                                    icon.into_any_element()
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pulse_step = Some(id);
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
        let (done_word, undo) = if c.is_project() {
            ("Mark done", "Mark not done")
        } else {
            ("Mark submitted", "Mark not submitted")
        };
        let action: AnyElement = match a.status.as_str() {
            "pending" => div()
                .flex()
                .flex_none()
                .gap(px(10.))
                .child(
                    ui::ghost("submit", None, done_word, &t)
                        .on_click(cx.listener(|this, _, _, cx| this.set_status("submitted", cx))),
                )
                .child(
                    ui::button("hand-in", Some("ext"), "Hand in", &t)
                        .on_click(cx.listener(|this, _, w, cx| this.toggle_handin(w, cx))),
                )
                .into_any_element(),
            "submitted" => ui::ghost("unsubmit", None, undo, &t)
                .on_click(cx.listener(|this, _, _, cx| this.set_status("pending", cx)))
                .into_any_element(),
            "graded" => ui::button("to-cv", Some("award"), "Save as CV record", &t)
                .on_click(cx.listener(|this, _, _, cx| this.save_to_cv(cx)))
                .into_any_element(),
            _ => div().into_any_element(),
        };
        let course_id = c.id;
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(if self.pulse_status {
                let key = format!("pop-status-{}-{}", a.id, a.status);
                ui::badge_pop(ui::kind_icon(&a.kind), hue, 36., key.into(), &t)
            } else {
                ui::badge(ui::kind_icon(&a.kind), hue, 36., &t)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(
                        if c.is_project() {
                            format!("Deadline · {}", c.name)
                        } else {
                            format!("{} · {}% of {}", ui::kind_word(&a.kind), a.weight, c.name)
                        },
                        &t,
                    )),
            )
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
            .child(files::card(
                &self.links,
                "Link a Spectrum project, folder or file",
                &t,
                cx,
            ))
            .child(ui::label(
                format!("Steps · {done} of {} done", self.steps.len()),
                &t,
            ))
            .child(self.steps_panel(&t, cx))
            .child(ui::label(format!("References · {}", self.refs.len()), &t))
            .child(self.refs_panel(&t, cx));
        let right = div()
            .when(!narrow, |r| r.w(gpui_kit::relative(0.45)).flex_none())
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(!c.is_project(), |r| {
                r.child(ui::label("Mark", &t))
                    .child(self.mark_panel(&a, &c, &t, cx))
            });
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let edit = self.edit.clone();
        let sheet = self.sheet.as_ref().map(|(s, _)| s.clone());
        let problem = self
            .problem
            .as_ref()
            .map(|p| ui::error_box("a-err", p, self.original, &t, toggle));
        // drawn once: in the hand-in panel while that is open, else under the tags
        let (in_panel, in_page) = if self.handin.panel.is_some() {
            (problem, None)
        } else {
            (None, problem)
        };
        // `overflow_y_scrollbar` with our own handle, for `fail`. The reveals must not shrink.
        let page = main_column()
            .id("assessment")
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .lock_scroll_axis()
            .child(head)
            .when_some(edit, |m, e| {
                let panel = self.edit_panel(&e, &t, cx);
                let panel = crate::motion::reveal("edit-reveal", panel, window, cx);
                m.child(div().flex_none().child(panel))
            })
            .when_some(self.handin.panel.as_ref(), |m, p| {
                let panel = self.handin_panel(p, in_panel, done_word, &t, cx);
                let panel = crate::motion::reveal("handin-reveal", panel, window, cx);
                m.child(div().flex_none().child(panel))
            })
            .child(tags)
            .children(self.handed_line(&t))
            .children(in_page)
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
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(ScrollBounce::new("assessment-bounce", &self.scroll, page))
                    .vertical_scrollbar(&self.scroll),
            )
            .when_some(sheet, gpui_kit::ParentElement::child)
            .when_some(
                self.ref_sheet.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
            .into_any_element()
    }
}
