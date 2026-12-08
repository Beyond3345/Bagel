//! One assessment: its course and due date, steps, mark, and (from Phase 2) working files and
//! references.

use bagel_core::Error;
use bagel_core::courses::{self, Assessment, AssessmentInput, Course};
use bagel_core::grades;
use bagel_core::steps::{self, Step};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{days_left, main_column, percent};
use crate::shell::{Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem, hue_of};

pub struct AssessmentPage {
    a: Option<Assessment>,
    course: Option<Course>,
    steps: Vec<Step>,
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

    fn typed_score(&self, cx: &Context<Self>) -> Option<Result<f64, Error>> {
        let text = self.score.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return None;
        }
        let max = self.a.as_ref().map_or(100.0, |a| a.max_score);
        Some(
            text.parse::<f64>()
                .ok()
                .filter(|v| (0.0..=max).contains(v))
                .ok_or_else(|| {
                    Error::Rule(format!(
                        "Enter the score as a number from 0 to {}.",
                        trim(max)
                    ))
                }),
        )
    }

    fn save_score(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let r = match self.typed_score(cx) {
            None => return,
            Some(Err(e)) => Err(e),
            Some(Ok(v)) => courses::set_score(&db(cx), id, Some(v)),
        };
        self.done(r, cx);
    }

    fn set_status(&mut self, status: &'static str, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let r = courses::set_status(&db(cx), id, status);
        self.done(r, cx);
    }

    fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        if self.edit.take().is_some() {
            return cx.notify();
        }
        let values = [
            a.title,
            a.weight.to_string(),
            a.due.replace('T', " "),
            trim(a.max_score),
        ];
        self.edit = Some(values.map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v))));
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(edit)) = (self.a.clone(), self.edit.clone()) else {
            return;
        };
        let [title, weight, due, max] = edit.map(|i| i.read(cx).value().trim().to_owned());
        let r = (|| -> bagel_core::Result<()> {
            let weight = weight.trim_end_matches('%').parse::<u32>().map_err(|_| {
                Error::Rule("Enter the weight as a whole percentage, for example 15.".into())
            })?;
            let max = max
                .parse::<f64>()
                .ok()
                .filter(|m| *m > 0.0)
                .ok_or_else(|| {
                    Error::Rule(
                        "The maximum score must be a number above 0, for example 100.".into(),
                    )
                })?;
            courses::update_assessment(
                &db(cx),
                a.id,
                &AssessmentInput {
                    kind: a.kind.clone(),
                    title,
                    weight,
                    due,
                    max_score: Some(max),
                },
            )
        })();
        if r.is_ok() {
            self.edit = None;
        }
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

    #[allow(clippy::many_single_char_names)] // a, c, t, as in the rest of the screen
    fn mark_panel(
        &self,
        a: &Assessment,
        c: &Course,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let conn = db(cx);
        let list = courses::assessments(&conn, c.id).unwrap_or_default();
        let standing = |score: Option<f64>| {
            let marks: Vec<_> = list
                .iter()
                .map(|x| {
                    if x.id == a.id {
                        grades::Mark { score, ..x.mark() }
                    } else {
                        x.mark()
                    }
                })
                .collect();
            grades::standing(&marks, c.target)
        };
        let (title, detail) = match (a.score, self.typed_score(cx)) {
            (_, Some(Ok(v))) => {
                let s = standing(Some(v));
                (
                    format!(
                        "{} / {} would be {}",
                        trim(v),
                        trim(a.max_score),
                        percent(v / a.max_score * 100.0)
                    ),
                    format!(
                        "{} would stand at {} so far, {} of 100 banked.{}",
                        c.code,
                        s.so_far.map_or("–".into(), percent),
                        (s.banked * 10.0).round() / 10.0,
                        s.needed
                            .map(|n| format!(" You would need {} on the rest.", percent(n)))
                            .unwrap_or_default()
                    ),
                )
            }
            (Some(v), _) => (
                format!(
                    "Marked {} / {} ({})",
                    trim(v),
                    trim(a.max_score),
                    percent(v / a.max_score * 100.0)
                ),
                format!("Counts {}% toward {}.", a.weight, c.code),
            ),
            (None, _) => {
                let s = standing(None);
                (
                    "Not marked yet".into(),
                    format!(
                        "Counts {}% toward {}.{}",
                        a.weight,
                        c.code,
                        s.needed
                            .map(|n| format!(" You need {} across what is left.", percent(n)))
                            .unwrap_or_default()
                    ),
                )
            }
        };
        let mut row = ui::row(t, true)
            .child(ui::title_detail(title, detail, t))
            .child(div().w(px(64.)).flex_none().child(Input::new(&self.score)))
            .child(ui::muted(format!("/ {}", trim(a.max_score)), t))
            .child(
                ui::button("save-score", None, "Save", t)
                    .on_click(cx.listener(|this, _, _, cx| this.save_score(cx))),
            );
        if a.score.is_some() {
            row = row.child(
                ui::ghost("clear-score", None, "Clear", t).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.score.update(cx, |s, cx| s.set_value("", w, cx));
                        let r = this
                            .a
                            .as_ref()
                            .map_or(Ok(()), |a| courses::set_score(&db(cx), a.id, None));
                        this.done(r, cx);
                    },
                )),
            );
        }
        ui::panel(t).child(row)
    }

    fn edit_panel(edit: &[Entity<InputState>; 4], t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let names = ["Title", "Weight %", "Due (YYYY-MM-DD HH:MM)", "Out of"];
        let widths = [0., 80., 170., 70.];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(div().flex().gap(px(8.)).items_end().children(
                edit.iter().zip(names).zip(widths).map(|((i, n), w)| {
                    let f = ui::field(n, Input::new(i), t);
                    if w > 0. {
                        f.w(px(w)).flex_none()
                    } else {
                        f.flex_grow(1.)
                    }
                }),
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-a", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                    )
                    .child(
                        ui::ghost("cancel-a", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.edit = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_grow(1.))
                    .child(
                        ui::ghost("remove-a", None, "Remove assessment", t)
                            .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .child(ui::label("Working files", &t))
            .child(
                ui::panel(&t).child(
                    ui::row(&t, true)
                        .child(ui::ui_icon("plus", 15., t.faint))
                        .child(ui::muted(
                            "Linking a Spectrum project, folder or file comes with the Library.",
                            &t,
                        )),
                ),
            )
            .child(ui::label(
                format!("Steps · {done} of {} done", self.steps.len()),
                &t,
            ))
            .child(self.steps_panel(&t, cx));
        let right = div()
            .w(gpui_kit::relative(0.45))
            .flex_none()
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
        main_column()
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
                    .gap(px(14.))
                    .items_start()
                    .child(left)
                    .child(right),
            )
            .into_any_element()
    }
}
