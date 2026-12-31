//! The row that adds an assessment or a project's deadline: under a course's table, and on Today,
//! where chips say which course it is for.

use bagel_core::courses::{self, AssessmentInput, Course, KINDS};
use bagel_core::{grades, import};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use crate::calendar::{self, CalendarState};
use crate::form::{self, Unsaved};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui::{self, Problem, hue_of};

/// The time until another is typed.
const DUE_TIME: &str = "23:59";

pub enum Added {
    /// A new assessment, with this id.
    Yes(i64),
    /// It wasn't: the row says why.
    No,
    /// Escape, with nothing open in the row.
    Escape,
}

pub struct AddRow {
    course: Option<Course>,
    /// The courses to choose from; none on a course's own page.
    choices: Vec<Course>,
    inputs: [Entity<InputState>; 4],
    /// The kind picked, an index into `KINDS`; before that it is guessed from the title.
    kind: Option<usize>,
    /// The importance of a project's deadline, an index into `next::IMPORTANCE`.
    importance: usize,
    calendar: Option<CalendarState>,
    unsaved: Unsaved,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Added> for AddRow {}

fn title_hint(course: Option<&Course>) -> &'static str {
    if course.is_some_and(Course::is_project) {
        "Deadline, e.g. Round 1 submission"
    } else {
        "Title, e.g. Quiz 3"
    }
}

impl AddRow {
    /// For `course`, or for one of `choices`: the only one is chosen already.
    pub fn new(
        course: Option<Course>,
        choices: Vec<Course>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let course = course.or_else(|| match choices.as_slice() {
            [one] => Some(one.clone()),
            _ => None,
        });
        let hints = [title_hint(course.as_ref()), "Weight %", "Due, e.g. 11 Dec"];
        let [title, weight, due] =
            hints.map(|hint| cx.new(|cx| InputState::new(window, cx).placeholder(hint)));
        let time = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(DUE_TIME)
                .default_value(DUE_TIME)
        });
        let inputs = [title, weight, due, time];
        Self {
            course,
            choices,
            kind: None,
            importance: 1,
            calendar: None,
            unsaved: Unsaved::opened(form::values(&inputs, cx)),
            inputs,
            problem: None,
            original: false,
        }
    }

    /// The courses as they are now; a chosen one that is gone is chosen no more.
    pub fn choose_from(&mut self, choices: Vec<Course>, cx: &mut Context<Self>) {
        self.course = (self.course.take())
            .and_then(|c| choices.iter().find(|x| x.id == c.id).cloned())
            .or_else(|| choices.first().filter(|_| choices.len() == 1).cloned());
        self.choices = choices;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.inputs[0].update(cx, |s, cx| s.focus(window, cx));
    }

    /// Whether the row can go with nothing lost. If not, it asks.
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.unsaved.may_close(&form::values(&self.inputs, cx))
    }

    fn id(&self) -> i64 {
        self.course.as_ref().map_or(0, |c| c.id)
    }

    fn project(&self) -> bool {
        self.course.as_ref().is_some_and(Course::is_project)
    }

    fn choose(&mut self, course: Course, window: &mut Window, cx: &mut Context<Self>) {
        let hint = title_hint(Some(&course));
        self.inputs[0].update(cx, |s, cx| {
            s.set_placeholder(hint, window, cx);
            s.focus(window, cx);
        });
        self.course = Some(course);
        self.problem = None;
        cx.notify();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, weight, date, time] = self
            .inputs
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let project = self.project();
        let kind = if project {
            "project"
        } else {
            self.kind
                .map_or_else(|| import::kind_from_title(&title), |k| KINDS[k])
        };
        let r = (|| {
            if self.course.is_none() {
                return Err(bagel_core::Error::Rule(
                    "Choose the course it is for first.".into(),
                ));
            }
            let weight = if project {
                bagel_core::next::IMPORTANCE[self.importance].1
            } else {
                grades::parse_weight(&weight)?
            };
            let input = AssessmentInput {
                kind: kind.into(),
                title,
                weight,
                due: courses::due(&db(cx), self.id(), &date, &time)?,
                max_score: None,
            };
            courses::add_assessment(&db(cx), self.id(), &input)
        })();
        match r {
            Ok(id) => {
                self.clear(window, cx);
                self.focus(window, cx);
                cx.emit(Added::Yes(id));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.emit(Added::No);
            }
        }
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.kind = None;
        self.importance = 1;
        self.calendar = None;
        self.problem = None;
        self.unsaved.keep();
        for (input, empty) in self.inputs.iter().zip(["", "", "", DUE_TIME]) {
            input.update(cx, |s, cx| s.set_value(empty, window, cx));
        }
        cx.notify();
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.take().is_some() {
            self.inputs[2].update(cx, |s, cx| s.focus(window, cx));
        } else {
            cx.emit(Added::Escape);
        }
        cx.notify();
    }

    /// The courses, then the projects, as chips.
    fn chips(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let chosen = self.course.as_ref().map(|c| c.id);
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(self.choices.iter().enumerate().map(|(i, c)| {
                let on = chosen == Some(c.id);
                let (k, _) = t.hue(hue_of(c.hue.as_deref()));
                let glyph = crate::assets::course_icon(c.icon_or_default());
                let course = c.clone();
                ui::choice(div().id(("for", i)), on, c.short().to_owned(), t)
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .px(px(9.))
                    .min_h(px(28.))
                    .max_w(px(220.))
                    .rounded(px(99.))
                    .border_1()
                    .text_size(px(11.5))
                    .cursor_pointer()
                    .when(on, |s| {
                        s.bg(t.subtle)
                            .border_color(t.line_strong)
                            .text_color(t.text)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!on, |s| {
                        s.border_color(t.line)
                            .text_color(t.mute)
                            .hover(|s| s.bg(t.subtle))
                    })
                    .child(ui::icon(glyph, 13., k))
                    .child(div().min_w_0().truncate().child(c.short().to_owned()))
                    .on_click(cx.listener(move |this, _, w, cx| this.choose(course.clone(), w, cx)))
            }))
    }

    /// The kind of an assessment, or a deadline's importance.
    fn kinds(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        if self.project() {
            let words = bagel_core::next::IMPORTANCE.map(|(w, _)| w);
            return div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ui::muted("Importance", t))
                .child(ui::seg(
                    "importance",
                    &words,
                    self.importance,
                    t,
                    move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.importance = i;
                            cx.notify();
                        });
                    },
                ));
        }
        let guess = import::kind_from_title(&self.inputs[0].read(cx).value());
        let selected = self
            .kind
            .unwrap_or_else(|| KINDS.iter().position(|k| *k == guess).unwrap_or(0));
        let words = KINDS.map(ui::kind_word);
        ui::seg(
            "kind",
            &words.each_ref().map(String::as_str),
            selected,
            t,
            move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.kind = Some(i);
                    cx.notify();
                });
            },
        )
    }

    /// The calendar button beside the due date, with its popover when open.
    fn calendar_button(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let due_text = self.inputs[2].read(cx).value().to_string();
        let selected_day = courses::due_day(&db(cx), self.id(), &due_text);
        let cal_shift = cx.entity();
        let cal_pick = cx.entity();
        let open = self.calendar.is_some();
        div()
            .relative()
            .child(calendar::button(
                "due-cal-btn",
                t,
                cx.listener(move |this, (), _, cx| {
                    this.calendar = if open {
                        None
                    } else {
                        let text = this.inputs[2].read(cx).value().to_string();
                        Some(CalendarState::for_due(&db(cx), this.id(), &text))
                    };
                    cx.notify();
                }),
            ))
            .when_some(self.calendar, |d, cal| {
                let close = cx.entity();
                d.child(calendar::popover(
                    calendar::view(
                        "add-cal",
                        cal,
                        selected_day,
                        t,
                        move |delta, _, cx| {
                            cal_shift.update(cx, |this, cx| {
                                if let Some(c) = this.calendar.as_mut() {
                                    c.shift(delta);
                                    cx.notify();
                                }
                            });
                        },
                        move |date, window, cx| {
                            cal_pick.update(cx, |this, cx| {
                                this.inputs[2].update(cx, |s, cx| {
                                    s.set_value(date.format("%Y-%m-%d").to_string(), window, cx);
                                    // the calendar goes, with the keyboard if it had it
                                    s.focus(window, cx);
                                });
                                this.calendar = None;
                                cx.notify();
                            });
                        },
                    ),
                    move |_, cx| {
                        close.update(cx, |this, cx| {
                            this.calendar = None;
                            cx.notify();
                        });
                    },
                ))
            })
    }
}

impl Render for AddRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.unsaved.changed(&form::values(&self.inputs, cx)) {
            crate::shell::busy(cx);
        }
        let t = &ui::theme(cx);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let problem =
            (self.problem.as_ref()).map(|p| ui::error_box("add-err", p, self.original, t, toggle));
        let project = self.project();
        let fixed = |i: usize, w: f32| div().w(px(w)).child(Input::new(&self.inputs[i]));
        let fields = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_grow(1.)
                    .min_w(px(140.))
                    .child(Input::new(&self.inputs[0])),
            )
            .when(!project, |r| r.child(fixed(1, 88.)))
            .child(fixed(2, 128.))
            .child(self.calendar_button(t, cx))
            .child(fixed(3, 68.))
            .child(
                ui::button("add-a", Some("plus"), "Add", t)
                    .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
            );
        let row = form::keys(ui::panel(t), Self::add, Self::escape, cx)
            .p(px(10.))
            .gap(px(8.))
            .when(!self.choices.is_empty(), |p| p.child(self.chips(t, cx)))
            .child(self.kinds(t, cx))
            .child(fields)
            .children(
                self.unsaved
                    .question(t, Self::clear, |this, _, _| this.unsaved.keep(), cx),
            );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(row)
            .children(problem)
    }
}
