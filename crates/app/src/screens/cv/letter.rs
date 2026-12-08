//! The reference letter sheet (render 9): the referee, a status of three words, the dates, the
//! letter's file kept inside Bagel, and the applications it serves.

use bagel_core::cv::{
    self, Application, Attachment, FileOwner, LETTER_STATUSES, LetterInput, Person,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, hsla, px,
};

use super::{Closed, files_panel, text};
use crate::assets;
use crate::shell::db;
use crate::theme::Hue;
use crate::ui::{self, Problem};

pub struct LetterSheet {
    /// `None` until a new letter is first saved.
    id: Option<i64>,
    referee: Option<Person>,
    people: Vec<Person>,
    status: usize,
    /// Asked on, received on, purpose.
    fields: [Entity<InputState>; 3],
    files: Vec<Attachment>,
    used: Vec<Application>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for LetterSheet {}

impl LetterSheet {
    pub fn new(id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = [
            "YYYY-MM-DD",
            "YYYY-MM-DD",
            "What it is for, for example scholarships",
        ]
        .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)));
        let mut me = Self {
            id,
            referee: None,
            people: cv::people(&db(cx)).unwrap_or_default(),
            status: 0,
            fields,
            files: Vec::new(),
            used: Vec::new(),
            problem: None,
            original: false,
        };
        if let Some(id) = id {
            me.load(id, window, cx);
        }
        me
    }

    fn load(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<()> {
            let l = cv::letter(&conn, id)?;
            self.referee = Some(cv::person(&conn, l.referee_id)?);
            self.status = LETTER_STATUSES
                .iter()
                .position(|s| *s == l.status)
                .unwrap_or(0);
            let values = [l.asked_on, l.received_on, l.purpose].map(Option::unwrap_or_default);
            for (f, v) in self.fields.iter().zip(values) {
                f.update(cx, |s, cx| s.set_value(v, window, cx));
            }
            self.files = cv::attachments(&conn, FileOwner::Letter(id))?;
            self.used = cv::used_in(&conn, id, true)?;
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
    }

    /// Saves; `close` then closes the sheet, else it stays open (to attach the file).
    fn save(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(referee) = self.referee.as_ref().map(|p| p.id) else {
            self.problem = Some(
                bagel_core::Error::Rule(
                    "Choose the referee first. Add them under People if they are not listed."
                        .into(),
                )
                .into(),
            );
            cx.notify();
            return;
        };
        let [asked, received, purpose] = &self.fields;
        let mut l = LetterInput {
            referee_id: referee,
            asked_on: Some(text(asked, cx)),
            received_on: Some(text(received, cx)),
            purpose: Some(text(purpose, cx)),
            notes: None,
            status: LETTER_STATUSES[self.status].into(),
        };
        let conn = db(cx);
        let r = match self.id {
            Some(id) => cv::letter(&conn, id).and_then(|old| {
                l.notes = old.notes;
                cv::update_letter(&conn, id, &l).map(|()| id)
            }),
            None => cv::add_letter(&conn, &l),
        };
        match r {
            Ok(_) if close => cx.emit(Closed(true)),
            Ok(id) => {
                self.id = Some(id);
                self.problem = None;
                self.load(id, window, cx);
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    fn after_files(
        &mut self,
        r: bagel_core::Result<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (r, self.id) {
            (Ok(()), Some(id)) => self.load(id, window, cx),
            (Err(e), _) => self.problem = Some(e.into()),
            _ => {}
        }
        cx.notify();
    }
}

impl Render for LetterSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let [asked, received, purpose] = &self.fields;
        let who = self.referee.as_ref().map_or_else(
            || {
                let mut pick = div().flex().flex_wrap().gap(px(6.));
                for p in &self.people {
                    let person = p.clone();
                    pick = pick.child(
                        ui::button(
                            ("referee", u64::try_from(p.id).unwrap_or_default()),
                            Some("user"),
                            &p.name,
                            &t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.referee = Some(person.clone());
                            cx.notify();
                        })),
                    );
                }
                if self.people.is_empty() {
                    pick = pick.child(ui::muted(
                        "Nobody saved yet. Add the referee under People first, then come back.",
                        &t,
                    ));
                }
                ui::field("Referee", pick, &t)
            },
            |p| {
                let detail = [
                    [p.role.clone(), p.organisation.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(", "),
                    p.email.clone().unwrap_or_default(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::badge_at(assets::ui_icon("user"), Hue::Emerald, 36., &t))
                    .child(ui::title_detail(p.name.clone(), detail, &t))
            },
        );
        let toggle = {
            let me = me.clone();
            move |_: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        let files = match self.id {
            Some(id) => files_panel(
                FileOwner::Letter(id),
                &self.files,
                &t,
                cx,
                Self::after_files,
            ),
            None => ui::panel(&t).child(
                ui::row(&t, true)
                    .child(ui::muted("Save the letter to attach its file.", &t).flex_grow(1.))
                    .child(
                        ui::button("l-keep", Some("check"), "Save", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.save(false, w, cx))),
                    ),
            ),
        };
        let mut used = ui::panel(&t);
        for (i, a) in self.used.iter().enumerate() {
            used = used.child(
                ui::row(&t, i + 1 == self.used.len())
                    .child(ui::ui_icon("award", 15., t.faint))
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(a.status.clone(), &t)),
            );
        }
        if self.used.is_empty() {
            used = used.child(ui::row(&t, true).child(ui::muted(
                "No application uses this letter yet. Add it from an application.",
                &t,
            )));
        }
        let body =
            div()
                .id("letter-body")
                .flex_shrink(1.)
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(10.))
                .px(px(16.))
                .py(px(14.))
                .child(who)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_grow(1.).child(ui::label("Status", &t)))
                        .child(ui::seg(
                            "l-status",
                            &["To ask", "Asked", "Received"],
                            self.status,
                            &t,
                            move |i, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.status = i;
                                    cx.notify();
                                });
                            },
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(ui::field("Asked on", Input::new(asked), &t).flex_1())
                        .child(ui::field("Received on", Input::new(received), &t).flex_1()),
                )
                .child(ui::field("For", Input::new(purpose), &t))
                .when_some(self.problem.as_ref(), |d, p| {
                    d.child(ui::error_box("letter-err", p, self.original, &t, toggle))
                })
                .child(ui::label(format!("Letter · {}", self.files.len()), &t))
                .child(files)
                .child(ui::label(format!("Used in · {}", self.used.len()), &t))
                .child(used)
                .when_some(self.id, |d, id| {
                    d.child(div().flex().child(
                        ui::ghost("l-del", None, "Delete letter", &t).on_click(cx.listener(
                            move |this, _, _, cx| match cv::remove_letter(&db(cx), id) {
                                Ok(()) => cx.emit(Closed(true)),
                                Err(e) => {
                                    this.problem = Some(e.into());
                                    cx.notify();
                                }
                            },
                        )),
                    ))
                });
        let card =
            ui::panel(&t)
                .w(px(520.))
                .max_h_full()
                .rounded(px(12.))
                .overflow_hidden()
                .child(
                    div()
                        .h(px(36.))
                        .flex_none()
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .border_b_1()
                        .border_color(t.line)
                        .child(
                            div()
                                .flex_grow(1.)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Reference letter"),
                        )
                        .child(ui::ghost("l-cancel", None, "Cancel", &t).on_click(
                            cx.listener(|this, _, _, cx| cx.emit(Closed(this.id.is_some()))),
                        ))
                        .child(
                            ui::button("l-done", Some("check"), "Done", &t)
                                .on_click(cx.listener(|this, _, w, cx| this.save(true, w, cx))),
                        ),
                )
                .child(body);
        div()
            .id("letter-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .justify_center()
            .p(px(16.))
            .child(
                div()
                    .id("letter-card")
                    .occlude()
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}
