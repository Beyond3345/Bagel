//! Editing an application: kind, title, organisation, deadline, status, the advert, and the cover
//! letter's recipient and subject line. Deleting one keeps its records and letters.

use bagel_core::cv::{self, APPLICATION_KINDS, APPLICATION_STATUSES, ApplicationInput};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::ApplicationPage;
use crate::screens::cv::{ask_first, count};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

impl ApplicationPage {
    pub(super) fn open_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing {
            // closing it with Edit again keeps what was typed; Cancel is what drops it
            self.editing = !self.leave(window, cx);
            cx.notify();
            return;
        }
        let Some(a) = self.app.clone() else { return };
        let due = a
            .due
            .as_deref()
            .map_or_default(|d| d.replace('T', " ").replace(" 23:59", ""));
        let values = [
            a.title,
            a.organisation.unwrap_or_default(),
            due,
            a.subject.unwrap_or_default(),
        ];
        for (f, v) in self.fields.iter().zip(values) {
            f.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        for (f, v) in self.areas.iter().zip([a.description, a.recipient]) {
            let v = v.unwrap_or_default();
            f.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.kind = APPLICATION_KINDS
            .iter()
            .position(|k| *k == a.kind)
            .unwrap_or(0);
        self.status = APPLICATION_STATUSES
            .iter()
            .position(|k| *k == a.status)
            .unwrap_or(0);
        self.editing = true;
        self.clean = self.typed(cx);
        cx.notify();
    }

    fn typed(&self, cx: &App) -> Vec<String> {
        let fields = self.fields.iter().map(|f| f.read(cx).value().to_string());
        let areas = self.areas.iter().map(|f| f.read(cx).value().to_string());
        fields
            .chain(areas)
            .map(|v| v.trim().to_owned())
            .chain([self.kind.to_string(), self.status.to_string()])
            .collect()
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.editing && self.typed(cx) != self.clean
    }

    /// Before the page goes away: saves the form. `false` means it couldn't be, and the page
    /// shows why.
    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.unsaved(cx) {
            return true;
        }
        let r = self.write(cx);
        let saved = r.is_ok();
        self.done(r, window, cx);
        if saved {
            self.clean = self.typed(cx);
            crate::sync::soon(cx);
            cx.emit(Nav::Say("Saved what you typed.".into()));
        }
        saved
    }

    pub(super) fn save_on_quit(&mut self, cx: &mut Context<Self>) {
        if self.unsaved(cx)
            && let Err(e) = self.write(cx)
        {
            tracing::warn!(%e, "an application was not saved on quitting");
        }
    }

    fn write(&self, cx: &App) -> bagel_core::Result<()> {
        let [title, org, due, subject] = self
            .fields
            .clone()
            .map(|f| f.read(cx).value().trim().to_owned());
        let [description, recipient] = self
            .areas
            .clone()
            .map(|f| f.read(cx).value().trim().to_owned());
        let a = ApplicationInput {
            kind: APPLICATION_KINDS[self.kind].into(),
            title,
            organisation: Some(org),
            due: Some(due),
            description: Some(description),
            recipient: Some(recipient),
            subject: Some(subject),
            status: APPLICATION_STATUSES[self.status].into(),
        };
        cv::update_application(&db(cx), self.id, &a)
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let r = self.write(cx);
        if r.is_ok() {
            self.editing = false;
            self.removed.clear();
        }
        self.done(r, window, cx);
    }

    #[allow(clippy::too_many_lines)] // the form, read top to bottom
    pub(super) fn form(&self, t: &BagelTheme, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let [title, org, due, subject] = &self.fields;
        let (me, me2) = (cx.entity(), cx.entity());
        let id = self.id;
        let yes = cx.listener(move |this, _: &ClickEvent, _, cx| {
            match cv::remove_application(&db(cx), id) {
                Ok(()) => {
                    this.editing = false; // nothing left to save on the way out
                    cx.emit(Nav::Changed);
                    cx.emit(Nav::Go(Route::Cv(CvAt::Applications)));
                }
                Err(e) => {
                    this.problem = Some(e.into());
                    cx.notify();
                }
            }
        });
        let remove = ask_first(
            "e-del",
            "Delete application",
            match self.files.len() {
                0 => "Delete this application?".to_owned(),
                n => format!("Delete this application with {}?", count(n, "file")),
            },
            "Delete",
            t,
            window,
            cx,
            yes,
        );
        ui::panel(t)
            .p(px(14.))
            .gap(px(10.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Edit application"),
            )
            .child(div().flex().flex_wrap().gap(px(8.)).child(ui::seg(
                "e-kind",
                &["Job", "Internship", "Scholarship", "Programme", "Other"],
                self.kind,
                t,
                move |i, _, cx| {
                    me.update(cx, |this, cx| {
                        this.kind = i;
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
                    .child(ui::field("Deadline", Input::new(due), t).w(px(220.))),
            )
            .child(ui::field(
                "Status",
                div().flex().child(ui::seg(
                    "e-status",
                    &[
                        "Planning",
                        "Drafting",
                        "Submitted",
                        "Successful",
                        "Unsuccessful",
                    ],
                    self.status,
                    t,
                    move |i, _, cx| {
                        me2.update(cx, |this, cx| {
                            this.status = i;
                            cx.notify();
                        });
                    },
                )),
                t,
            ))
            .child(ui::field(
                "The advert",
                div()
                    .h(px(90.))
                    .child(Textarea::new(&self.areas[0]).h_full()),
                t,
            ))
            .child(ui::field(
                "Cover letter: to",
                div()
                    .h(px(60.))
                    .child(Textarea::new(&self.areas[1]).h_full()),
                t,
            ))
            .child(ui::field(
                "Cover letter: subject line",
                Input::new(subject),
                t,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        ui::button("e-save", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                    )
                    .child(
                        ui::ghost("e-cancel", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.editing = false;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_grow(1.))
                    .child(remove),
            )
    }
}
