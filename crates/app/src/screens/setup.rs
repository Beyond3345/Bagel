//! First run: how the university counts. Asked once; Settings can change it later.

use bagel_core::calendar::{Calendar, YearStart};
use bagel_core::grades::Scale;
use bagel_core::study::{self, Study};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::shell::{Nav, Route, db};
use crate::ui::{self, Problem};

pub struct Setup {
    calendar: usize,
    start: usize,
    scale: usize,
    year: Entity<InputState>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for Setup {}

impl Setup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let year = cx.new(|cx| InputState::new(window, cx).default_value("Year 1"));
        Self {
            calendar: 0,
            start: 0,
            scale: 0,
            year,
            problem: None,
            original: false,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let s = Study {
            calendar: [Calendar::Semester, Calendar::Trimester][self.calendar],
            year_start: [YearStart::February, YearStart::September][self.start],
            scale: Scale::ALL[self.scale],
        };
        let year = self.year.read(cx).value();
        match study::first_run(&db(cx), s, &year, chrono::Local::now().date_naive()) {
            Ok(()) => cx.emit(Nav::Go(Route::Today)),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let pick = |set: fn(&mut Self, usize)| {
            let me = me.clone();
            move |i, _: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |this, cx| {
                    set(this, i);
                    cx.notify();
                });
            }
        };
        let toggle = {
            let me = me.clone();
            move |_: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        let card = ui::panel(&t)
            .w(px(480.))
            .p(px(20.))
            .gap(px(16.))
            .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child("Welcome to Bagel"))
            .child(ui::muted(
                "Tell Bagel how your university counts. It fills in this year's terms; you can rename them or change the dates on the Courses page.",
                &t,
            ))
            .child(ui::field("Your terms", ui::seg("cal", &["Semesters", "Trimesters"], self.calendar, &t, pick(|s, i| s.calendar = i)), &t))
            .child(ui::field("Term 1 starts in", ui::seg("start", &["February", "September"], self.start, &t, pick(|s, i| s.start = i)), &t))
            .child(ui::field(
                "Grades",
                ui::seg("scale", &["4.0 GPA", "4.3 GPA", "7-point GPA", "WAM"], self.scale, &t, pick(|s, i| s.scale = i)),
                &t,
            ))
            .child(ui::field("This year is called", div().w(px(200.)).child(Input::new(&self.year)), &t))
            .when_some(self.problem.as_ref(), |c, p| c.child(ui::error_box("setup-err", p, self.original, &t, toggle)))
            .child(
                div().flex().justify_end().child(
                    ui::button("start", Some("check"), "Start", &t).on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                ),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
}
