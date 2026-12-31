//! The Letters, Applications and People tabs: one list each, with the forms for a new application
//! and for a person. A letter opens in its own sheet.

use bagel_core::cv::{self, APPLICATION_KINDS, Application, ApplicationInput, PersonInput};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::leave::Values;
use super::{CvPage, New, ask_first, count, fill, fill_area, text, uid};
use crate::assets;
use crate::screens::files::add_row;
use crate::screens::{at_time, day_month, days_left};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// An application's status as a word and a hue.
pub fn status_tag(status: &str) -> (String, Option<Hue>) {
    let hue = match status {
        "drafting" => Some(Hue::Blue),
        "submitted" => Some(Hue::Purple),
        "successful" => Some(Hue::Emerald),
        _ => None,
    };
    (ui::kind_word(status), hue)
}

/// A letter's status: "To ask", "Asked", "Received".
pub fn letter_tag(status: &str) -> (String, Option<Hue>) {
    match status {
        "received" => ("Received".into(), Some(Hue::Emerald)),
        "asked" => ("Asked".into(), None),
        _ => ("To ask".into(), Some(Hue::Amber)),
    }
}

/// "24 Nov" from `2026-11-24`.
pub fn day(d: &str) -> String {
    chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").map_or_else(|_| d.to_owned(), day_month)
}

/// The person a form's values describe.
fn person(v: &Values) -> PersonInput {
    let [name, role, org, email, _, _, notes, _] = &v.text;
    PersonInput {
        name: name.clone(),
        role: Some(role.clone()),
        organisation: Some(org.clone()),
        email: Some(email.clone()),
        notes: Some(notes.clone()),
    }
}

impl CvPage {
    pub(super) fn fill_person(
        &mut self,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p = id
            .and_then(|id| self.people.iter().find(|p| p.id == id))
            .cloned();
        let get = |f: fn(&cv::Person) -> Option<String>| p.as_ref().and_then(f).unwrap_or_default();
        let [name, role, org, email, ..] = &self.fields;
        fill(
            name,
            get(|p| Some(p.name.clone())),
            "Name, for example Dr K. Y. Wong",
            window,
            cx,
        );
        fill(
            role,
            get(|p| p.role.clone()),
            "Role, for example Lecturer",
            window,
            cx,
        );
        fill(
            org,
            get(|p| p.organisation.clone()),
            "Organisation",
            window,
            cx,
        );
        fill(email, get(|p| p.email.clone()), "Email", window, cx);
        fill_area(
            &self.areas[0],
            get(|p| p.notes.clone()),
            "Notes",
            window,
            cx,
        );
    }

    pub(super) fn fill_new_application(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, org, due, ..] = &self.fields;
        fill(
            title,
            "",
            "Title, for example Faculty of Engineering Scholarship 2027",
            window,
            cx,
        );
        fill(org, "", "Organisation", window, cx);
        fill(due, "", "Deadline, e.g. 11 Dec", window, cx);
        self.pick = 2;
    }

    pub(super) fn write_person(&self, cx: &App) -> bagel_core::Result<i64> {
        let now = person(&self.now(cx));
        let conn = db(cx);
        match (self.new, self.at) {
            (None, CvAt::People(Some(id))) => {
                cv::edit_person(&conn, id, &person(&self.clean), &now).map(|()| id)
            }
            _ => cv::add_person(&conn, &now),
        }
    }

    pub(super) fn write_application(&self, cx: &App) -> bagel_core::Result<i64> {
        let [title, org, due, ..] = &self.fields;
        let a = ApplicationInput {
            kind: APPLICATION_KINDS[self.pick].into(),
            title: text(title, cx),
            organisation: Some(text(org, cx)),
            due: Some(text(due, cx)),
            status: "planning".into(),
            ..ApplicationInput::default()
        };
        cv::add_application(&db(cx), &a)
    }

    pub(super) fn add_application(&mut self, cx: &mut Context<Self>) {
        match self.write_application(cx) {
            Ok(id) => {
                // it is saved: leaving for its page must not add it again
                self.new = None;
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Application(id)));
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }

    pub(super) fn tab_heading(&self, tab: usize, t: &BagelTheme) -> Div {
        let (title, n) = match tab {
            1 => ("Reference letters", self.letters.len()),
            2 => ("Applications", self.apps.len()),
            _ => ("People", self.people.len()),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(ui::muted(n.to_string(), t))
    }

    pub(super) fn tab_body(
        &self,
        tab: usize,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        match tab {
            1 => self.letters_tab(t, cx),
            2 => self.apps_tab(t, cx),
            _ => self.people_tab(t, window, cx),
        }
    }

    fn letters_tab(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut p = ui::panel(t);
        for l in &self.letters {
            let id = l.id;
            let detail = [
                l.purpose.clone(),
                l.asked_on.as_deref().map(|d| format!("asked {}", day(d))),
                l.received_on
                    .as_deref()
                    .map(|d| format!("received {}", day(d))),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let (word, hue) = letter_tag(&l.status);
            p = p.child(
                ui::row(t, false)
                    .id(("letter", uid(id)))
                    .map(|d| ui::press(d, format!("Letter from {}", l.referee), t))
                    .cursor_pointer()
                    .hover(|r| r.bg(t.subtle))
                    .child(ui::badge_at(assets::ui_icon("mail"), Hue::Magenta, 24., t))
                    .child(ui::title_detail(l.referee.clone(), detail, t))
                    .child(ui::tag(word, hue, t))
                    .on_click(cx.listener(move |this, _, w, cx| this.open_letter(Some(id), w, cx))),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(p.child(
                add_row("Ask someone for a letter", t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_letter(None, w, cx))),
            ))
            .child(ui::muted(
                "A letter belongs to a referee, a saved person, and can serve several applications. \
                 A letter with no file is fine: many referees send theirs straight to the organisation.",
                t,
            ))
    }

    fn apps_tab(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let mut col = div().flex().flex_col().gap(px(10.));
        if self.new == Some(New::Application) {
            let [title, org, due, ..] = &self.fields;
            let me = cx.entity();
            col =
                col.child(
                    Self::form_keys(ui::panel(t), cx)
                        .p(px(14.))
                        .gap(px(10.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("New application"),
                        )
                        .child(div().flex().child(ui::seg(
                            "a-kind",
                            &["Job", "Internship", "Scholarship", "Programme", "Other"],
                            self.pick,
                            t,
                            move |i, _, cx| {
                                me.update(cx, |this, cx| {
                                    this.pick = i;
                                    cx.notify();
                                });
                            },
                        )))
                        .child(ui::field("Title", Input::new(title), t))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(
                                    ui::field("Organisation", Input::new(org), t)
                                        .flex_grow(1.)
                                        .min_w(px(220.)),
                                )
                                .child(ui::field("Deadline", Input::new(due), t).w(px(150.))),
                        )
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .child(
                                    ui::button("a-add", Some("check"), "Add and open", t).on_click(
                                        cx.listener(|this, _, _, cx| this.add_application(cx)),
                                    ),
                                )
                                .child(ui::ghost("a-cancel", None, "Cancel", t).on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_form(w, cx)),
                                )),
                        )
                        .children(self.question(t, cx)),
                );
        }
        let mut p = ui::panel(t);
        // what still has to be sent, then what waits for an answer, then the finished ones
        let step = |a: &Application| match a.status.as_str() {
            "planning" | "drafting" => 0,
            "submitted" => 1,
            _ => 2,
        };
        for a in (0..2).flat_map(|n| self.apps.iter().filter(move |a| step(a) == n)) {
            p = p.child(app_row(a, t, cx));
        }
        let done: Vec<_> = self.apps.iter().filter(|a| step(a) == 2).collect();
        if !done.is_empty() {
            let open = self.show_finished;
            p = p.child(
                ui::row(t, false)
                    .id("finished")
                    .map(|d| ui::press(d, "Finished applications", t))
                    .cursor_pointer()
                    .hover(|r| r.bg(t.subtle))
                    .aria_expanded(open)
                    .child(ui::ui_icon(if open { "chd" } else { "chr" }, 15., t.faint))
                    .child(ui::muted(format!("Finished · {}", done.len()), t))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_finished = !this.show_finished;
                        cx.notify();
                    })),
            );
            if open {
                p = p.children(done.into_iter().map(|a| app_row(a, t, cx)));
            }
        }
        col.child(p.child(
            add_row("Add an application", t)
                .on_click(cx.listener(|this, _, w, cx| this.start(New::Application, w, cx))),
        ))
        .child(
            div().flex().child(
                ui::button("a-import", Some("file"), "Import applications", t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_apps_import(w, cx))),
            ),
        )
        .child(ui::muted(
            "Jobs, internships, scholarships and programmes: a title, a deadline, a status, and the \
             records, letters and files that go into it.",
            t,
        ))
    }

    #[allow(clippy::too_many_lines)] // the person form and the list, read top to bottom
    fn people_tab(&self, t: &BagelTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let editing = match (self.new, self.at) {
            (Some(New::Person), _) => Some(None),
            (None, CvAt::People(Some(id))) => Some(Some(id)),
            _ => None,
        };
        let mut col = div().flex().flex_col().gap(px(10.));
        if let Some(id) = editing {
            let [name, role, org, email, ..] = &self.fields;
            let remove = id.map(|id| {
                let yes = cx.listener(move |this, _: &ClickEvent, w, cx| {
                    let r = crate::undo::record("Person deleted", cx, |c| cv::remove_person(c, id))
                        .map(|()| CvAt::People(None));
                    this.done(r, w, cx);
                });
                ask_first(
                    format!("p-del-{id}"),
                    "Delete",
                    "Delete this person?".into(),
                    "Delete",
                    t,
                    window,
                    cx,
                    yes,
                )
            });
            col = col.child(
                Self::form_keys(ui::panel(t), cx)
                    .p(px(14.))
                    .gap(px(10.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if id.is_some() {
                                "Edit person"
                            } else {
                                "New person"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                ui::field("Name", Input::new(name), t)
                                    .flex_grow(1.)
                                    .min_w(px(220.)),
                            )
                            .child(
                                ui::field("Role", Input::new(role), t)
                                    .flex_grow(1.)
                                    .min_w(px(180.)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .child(
                                ui::field("Organisation", Input::new(org), t)
                                    .flex_grow(1.)
                                    .min_w(px(220.)),
                            )
                            .child(
                                ui::field("Email", Input::new(email), t)
                                    .flex_grow(1.)
                                    .min_w(px(220.)),
                            ),
                    )
                    .child(ui::field(
                        "Notes",
                        div()
                            .h(px(60.))
                            .child(Textarea::new(&self.areas[0]).h_full()),
                        t,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                ui::button("p-save", Some("check"), "Save", t)
                                    .on_click(cx.listener(|this, _, w, cx| this.save_form(w, cx))),
                            )
                            .child(
                                ui::ghost("p-cancel", None, "Cancel", t).on_click(
                                    cx.listener(|this, _, w, cx| this.cancel_form(w, cx)),
                                ),
                            )
                            .children(self.discard(t, cx))
                            .child(div().flex_grow(1.))
                            .children(remove),
                    )
                    .children(self.question(t, cx)),
            );
        }
        let mut p = ui::panel(t);
        for (i, person) in self.people.iter().enumerate() {
            let id = person.id;
            let letters = self.letters.iter().filter(|l| l.referee_id == id).count();
            let detail = [
                person.role.clone(),
                person.organisation.clone(),
                person.email.clone(),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            p = p.child(
                ui::row(t, false)
                    .id(("person", uid(id)))
                    .map(|d| ui::press(d, person.name.clone(), t))
                    .cursor_pointer()
                    .when(i == 0, |r| r.rounded_t(ui::INSIDE))
                    .when(editing == Some(Some(id)), |r| r.bg(t.subtle))
                    .hover(|r| r.bg(t.subtle))
                    .child(ui::badge_at(assets::ui_icon("user"), Hue::Magenta, 24., t))
                    .child(ui::title_detail(person.name.clone(), detail, t))
                    .when(letters > 0, |r| {
                        r.child(ui::tag(count(letters, "letter"), None, t))
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.visit(CvAt::People(Some(id)), w, cx);
                    })),
            );
        }
        col.child(
            p.child(
                add_row("Add a person", t)
                    .on_click(cx.listener(|this, _, w, cx| this.start(New::Person, w, cx))),
            ),
        )
        .child(ui::muted(
            "Referees and contacts. A person with letters cannot be deleted until the letters are.",
            t,
        ))
    }
}

/// One application in the list, marked when its deadline is past or near.
fn app_row(a: &Application, t: &BagelTheme, cx: &mut Context<CvPage>) -> impl IntoElement + use<> {
    let id = a.id;
    let detail = [
        Some(ui::kind_word(&a.kind)),
        a.organisation.clone(),
        a.due_at()
            .map(|d| format!("due {}{}", d.format("%a %-d %b %Y"), at_time(d))),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let now = chrono::Local::now().naive_local();
    let near = (a.due_at())
        .filter(|_| matches!(a.status.as_str(), "planning" | "drafting"))
        .and_then(|d| {
            if d < now {
                Some(("Overdue".to_owned(), Hue::Red))
            } else if (d.date() - now.date()).num_days() <= 7 {
                Some((days_left(d, now), Hue::Amber))
            } else {
                None
            }
        });
    let (word, hue) = status_tag(&a.status);
    ui::row(t, false)
        .id(("app", uid(id)))
        .map(|d| ui::press(d, a.title.clone(), t))
        .cursor_pointer()
        .hover(|r| r.bg(t.subtle))
        .child(ui::badge_at(assets::ui_icon("award"), Hue::Magenta, 24., t))
        .child(ui::title_detail(a.title.clone(), detail, t))
        .when_some(near, |r, (word, hue)| r.child(ui::tag(word, Some(hue), t)))
        .child(ui::tag(word, hue, t))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Application(id)))))
}
