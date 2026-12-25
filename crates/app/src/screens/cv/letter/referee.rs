//! The letter sheet's referee: one of the people saved, or a new one added on the spot.

use bagel_core::cv::{self, Person, PersonInput};
use gpui_kit::component::input::{Enter, Input};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Context, Div, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::LetterSheet;
use crate::screens::cv::{text, uid};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl LetterSheet {
    /// Adds the person typed in the sheet and makes them the referee.
    pub(super) fn add_person(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.write_person(cx) {
            Ok(p) => {
                self.referee = Some(p);
                self.people = cv::people(&db(cx)).unwrap_or_default();
                self.choosing = false;
                self.problem = None;
                self.clear_person(window, cx);
                self.focus_dates(window, cx);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
        self.problem.is_none()
    }

    /// The field that had the keyboard goes away with the list of people.
    fn focus_dates(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.fields[0].update(cx, |s, cx| s.focus(window, cx));
    }

    fn clear_person(&self, window: &mut Window, cx: &mut Context<Self>) {
        for f in &self.person {
            f.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    pub(super) fn write_person(&self, cx: &App) -> bagel_core::Result<Person> {
        let [name, role, email] = self.person.each_ref().map(|f| text(f, cx));
        let conn = db(cx);
        let id = cv::add_person(
            &conn,
            &PersonInput {
                name,
                role: Some(role),
                email: Some(email),
                ..PersonInput::default()
            },
        )?;
        cv::person(&conn, id)
    }

    /// The people to pick the referee from, and a new one.
    pub(super) fn picker(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut pick = div().flex().flex_wrap().gap(px(6.));
        for p in &self.people {
            let person = p.clone();
            pick = pick.child(
                ui::button(("referee", uid(p.id)), Some("user"), &p.name, t).on_click(cx.listener(
                    move |this, _, w, cx| {
                        this.referee = Some(person.clone());
                        this.choosing = false;
                        this.problem = None; // it may be about the new person's name
                        // else Done would add who was half typed, and make them the referee
                        this.clear_person(w, cx);
                        this.focus_dates(w, cx);
                        cx.notify();
                    },
                )),
            );
        }
        let [name, role, email] = &self.person;
        div()
            // before the sheet's own Enter, which would also close it
            .on_action(cx.listener(|this, _: &Enter, w, cx| {
                this.add_person(w, cx);
            }))
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!self.people.is_empty(), |d| {
                d.child(ui::field("Referee", pick, t))
            })
            .child(ui::field(
                if self.people.is_empty() {
                    "Referee"
                } else {
                    "Or someone new"
                },
                Input::new(name),
                t,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(role)))
                    .child(div().flex_1().child(Input::new(email)))
                    .child(
                        ui::button("l-person", Some("plus"), "Add person", t).on_click(
                            cx.listener(|this, _, w, cx| {
                                this.add_person(w, cx);
                            }),
                        ),
                    ),
            )
    }
}
