//! The reference letter sheet (render 9): the referee, a status of three words, the dates, the
//! letter's file kept inside Bagel, and the applications it serves.

use bagel_core::Error;
use bagel_core::cv::{
    self, Application, Attachment, FileOwner, LETTER_STATUSES, LetterInput, Person,
};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window, div, hsla, px,
};

use super::{Closed, Left, ask_first, count, files_panel, text};
use crate::assets;
use crate::form::{self, Unsaved};
use crate::shell::{Nav, Route, db};
use crate::theme::Hue;
use crate::ui::{self, Problem};

mod referee;

pub struct LetterSheet {
    /// `None` until a new letter is first saved.
    id: Option<i64>,
    referee: Option<Person>,
    people: Vec<Person>,
    status: usize,
    /// The people are listed to pick the referee from.
    choosing: bool,
    /// Asked on, received on, purpose, notes.
    fields: [Entity<InputState>; 4],
    /// A new person: name, role, email. Empty unless `choosing`: what is typed here becomes the
    /// referee when the letter is saved.
    person: [Entity<InputState>; 3],
    /// The letter as it was last filled or saved.
    clean: LetterInput,
    asking: Unsaved,
    files: Vec<Attachment>,
    used: Vec<Application>,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Closed> for LetterSheet {}
impl EventEmitter<Nav> for LetterSheet {}

impl LetterSheet {
    pub fn new(id: Option<i64>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = [
            "e.g. 24 Nov 2026",
            "e.g. 2 Dec 2026",
            "What it is for, for example scholarships",
            "Notes for yourself (optional)",
        ]
        .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)));
        let person = [
            "Name, for example Dr K. Y. Wong",
            "Role (optional)",
            "Email (optional)",
        ]
        .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)));
        let people = cv::people(&db(cx));
        let problem = people.as_ref().err().map(|e| Problem {
            plain: e.to_string().into(),
            original: e.original().into(),
        });
        let mut me = Self {
            id,
            referee: None,
            people: people.unwrap_or_default(),
            status: 0,
            choosing: id.is_none(),
            fields,
            person,
            clean: LetterInput::default(),
            asking: Unsaved::default(),
            files: Vec::new(),
            used: Vec::new(),
            problem,
            original: false,
        };
        me.clean = me.typed(cx);
        if let Some(id) = id {
            me.load(id, window, cx);
        }
        let first = if me.choosing {
            &me.person[0]
        } else {
            &me.fields[0]
        };
        first.update(cx, |s, cx| s.focus(window, cx));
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
            let day = |d: Option<String>| {
                d.map_or_default(|d| {
                    chrono::NaiveDate::parse_from_str(&d, "%Y-%m-%d")
                        .map_or(d, |d| d.format("%-d %b %Y").to_string())
                })
            };
            let values = [
                day(l.asked_on),
                day(l.received_on),
                l.purpose.unwrap_or_default(),
                l.notes.unwrap_or_default(),
            ];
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
        self.choosing = false;
        self.clean = self.typed(cx);
        self.asking.keep();
    }

    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save(true, window, cx);
    }

    fn cancel(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(Closed(self.id.is_some()));
    }

    /// Escape: closes the sheet, or asks when something in it isn't saved.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let unchanged = !self.unsaved(cx);
        if self.asking.may_close_if(unchanged) {
            self.cancel(window, cx);
        }
        cx.notify();
    }

    /// Chooses a status, and fills in today where its date is empty.
    fn set_status(&mut self, status: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.status = status;
        // "Asked" and "Received" stand in the order of their dates
        if let Some(date) = status.checked_sub(1).and_then(|i| self.fields.get(i))
            && text(date, cx).is_empty()
        {
            let today = chrono::Local::now().format("%-d %b %Y").to_string();
            date.update(cx, |s, cx| s.set_value(today, window, cx));
        }
        cx.notify();
    }

    /// The letter as the sheet shows it.
    fn typed(&self, cx: &App) -> LetterInput {
        let [asked, received, purpose, notes] = self.fields.each_ref().map(|f| Some(text(f, cx)));
        // a date just filled in says how far the letter is
        let new = |now: &Option<String>, was: &Option<String>| {
            now.as_deref().is_some_and(|d| !d.is_empty())
                && was.as_deref().is_none_or(str::is_empty)
        };
        let status = if new(&received, &self.clean.received_on) {
            2
        } else if new(&asked, &self.clean.asked_on) {
            self.status.max(1)
        } else {
            self.status
        };
        LetterInput {
            referee_id: self.referee.as_ref().map_or(0, |p| p.id),
            asked_on: asked,
            received_on: received,
            purpose,
            notes,
            status: LETTER_STATUSES[status].into(),
        }
    }

    fn unsaved(&self, cx: &App) -> bool {
        self.typed(cx) != self.clean || self.person.iter().any(|f| !text(f, cx).is_empty())
    }

    /// Before the page goes away: saves the letter.
    pub(super) fn leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Left {
        if !self.unsaved(cx) {
            return Left::Unchanged;
        }
        self.save(false, window, cx);
        if self.unsaved(cx) {
            Left::Stay
        } else {
            Left::Saved
        }
    }

    pub(super) fn save_on_quit(&mut self, cx: &mut Context<Self>) {
        if self.unsaved(cx)
            && let Err(e) = self.write(cx)
        {
            tracing::warn!(%e, "a letter was not saved on quitting");
        }
    }

    /// Writes the letter, with a person typed but not added yet as its referee.
    fn write(&mut self, cx: &App) -> bagel_core::Result<i64> {
        if self.person.iter().any(|f| !text(f, cx).is_empty()) {
            self.referee = Some(self.write_person(cx)?);
        }
        if self.referee.is_none() {
            return Err(Error::Rule(
                "Choose the referee first, or add them as a new person.".into(),
            ));
        }
        let (l, conn) = (self.typed(cx), db(cx));
        match self.id {
            Some(id) => cv::edit_letter(&conn, id, &self.clean, &l).map(|()| id),
            None => cv::add_letter(&conn, &l),
        }
    }

    /// Saves; `close` then closes the sheet, else it stays open (to attach the file).
    fn save(&mut self, close: bool, window: &mut Window, cx: &mut Context<Self>) {
        // the person first and on their own, so that a wrong date doesn't add them twice
        if self.person.iter().any(|f| !text(f, cx).is_empty()) && !self.add_person(window, cx) {
            return;
        }
        match self.write(cx) {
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

    /// Reads only the files again: the dates and words typed stay.
    fn after_files(&mut self, r: bagel_core::Result<()>, _: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let Some(id) = self.id else { return };
        match cv::attachments(&db(cx), FileOwner::Letter(id)) {
            Ok(files) => self.files = files,
            Err(e) => self.problem = Some(e.into()),
        }
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        cx.notify();
    }
}

impl Render for LetterSheet {
    #[allow(clippy::too_many_lines)] // the sheet read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let [asked, received, purpose, notes] = &self.fields;
        let who = match self.referee.as_ref().filter(|_| !self.choosing) {
            None => self.picker(&t, cx),
            Some(p) => {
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
                    .child(ui::badge_at(assets::ui_icon("user"), Hue::Magenta, 36., &t))
                    .child(ui::title_detail(p.name.clone(), detail, &t))
                    .children(p.email.clone().filter(|e| is_email(e)).map(|email| {
                        ui::ghost("l-email", Some("mail"), "Email", &t)
                            .on_click(move |_, _, cx| cx.open_url(&format!("mailto:{email}")))
                    }))
                    .child(
                        ui::ghost("l-change", None, "Change", &t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.choosing = true;
                                cx.notify();
                            },
                        )),
                    )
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
        let files = match self.id {
            Some(id) => files_panel(
                FileOwner::Letter(id),
                &self.files,
                &t,
                window,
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
            let id = a.id;
            used = used.child(
                ui::row(&t, i + 1 == self.used.len())
                    .id(("l-used", u64::try_from(id).unwrap_or_default()))
                    .map(|d| ui::press(d, a.title.clone(), &t))
                    .cursor_pointer()
                    .hover(|r| r.bg(t.subtle))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Nav::Go(Route::Application(id)));
                    }))
                    .child(ui::ui_icon("award", 15., t.faint))
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w_0()
                            .truncate()
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(ui::kind_word(&a.status), &t)),
            );
        }
        if self.used.is_empty() {
            used = used.child(ui::row(&t, true).child(ui::muted(
                "No application uses this letter yet. Add it from an application.",
                &t,
            )));
        }
        let remove = self.id.map(|id| {
            let yes = cx.listener(move |this, _: &ClickEvent, _, cx| {
                match crate::undo::record("Letter deleted", cx, |c| cv::remove_letter(c, id)) {
                    Ok(()) => cx.emit(Closed(true)),
                    Err(e) => {
                        this.problem = Some(e.into());
                        cx.notify();
                    }
                }
            });
            let question = match self.files.len() {
                0 => "Delete this letter?".to_owned(),
                n => format!("Delete this letter with {}?", count(n, "file")),
            };
            ask_first(
                format!("l-del-{id}"),
                "Delete letter",
                question,
                "Delete",
                &t,
                window,
                cx,
                yes,
            )
        });
        let body = div()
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
                        move |i, window, cx| {
                            me.update(cx, |this, cx| {
                                this.set_status(i, window, cx);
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
            .child(ui::field("Notes", Input::new(notes), &t))
            .child(ui::label(format!("Letter · {}", self.files.len()), &t))
            .child(files)
            .child(ui::label(format!("Used in · {}", self.used.len()), &t))
            .child(used)
            .children(remove);
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.asking.keep();
        let asking = self.asking.question(&t, Self::cancel, keep, cx);
        let card = ui::panel(&t)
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
                    .child(
                        ui::ghost("l-cancel", None, "Cancel", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.cancel(w, cx))),
                    )
                    .child(
                        ui::button("l-done", Some("check"), "Done", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.done(w, cx))),
                    ),
            )
            .when_some(self.problem.as_ref(), |d, p| {
                // above the scrolling part, so it is seen wherever the sheet is scrolled to
                d.child(
                    div()
                        .flex_none()
                        .px(px(16.))
                        .pt(px(12.))
                        .child(ui::error_box("letter-err", p, self.original, &t, toggle)),
                )
            })
            .when_some(asking, |d, q| {
                d.child(div().flex_none().px(px(16.)).pt(px(12.)).child(q))
            })
            .child(body);
        form::keys(div(), Self::done, Self::escape, cx)
            .id("letter-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.18))
            .flex()
            .items_start()
            .justify_center()
            .p(px(16.))
            .child(
                ui::sheet_card("letter-card", window, cx)
                    .max_h_full()
                    .flex()
                    .child(card),
            )
    }
}

/// One plain address, which can stand in a `mailto:` link as it is.
fn is_email(text: &str) -> bool {
    let plain = |c: char| c.is_ascii_alphanumeric() || "@.-_+".contains(c);
    text.matches('@').count() == 1 && text.chars().all(plain)
}
