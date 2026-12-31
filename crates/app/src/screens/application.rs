//! One application (render 8): kind, deadline and status; the advert with its keyword chips and
//! the three-tier match; the records, letters and files it uses; and its folder in Spectrum.

mod export;
mod form;
mod parts;

use std::collections::HashSet;
use std::path::PathBuf;

use bagel_core::cv::{self, Application, ApplicationInput, Attachment, FileOwner, Letter, Match};
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled, Subscription,
    Window, div, px,
};

use super::cv::{bar, guard, second_click, status_tag};
use super::{days_left, main_column};
use crate::assets;
use crate::form::Unsaved;
use crate::shell::{CvAt, Nav, Page, Route, db};
use crate::theme::Hue;
use crate::ui::{self, Problem};
pub use export::ExportSheet;

#[allow(clippy::struct_excessive_bools)] // each is one part of the page, open or not
pub struct ApplicationPage {
    id: i64,
    app: Option<Application>,
    found: Match,
    ticked: HashSet<i64>,
    show_unrelated: bool,
    /// The advert is shown in full, not its first lines.
    whole_advert: bool,
    show_missing: bool,
    letters: Vec<Letter>,
    /// The other letters, while choosing one to add.
    picking: Option<Vec<Letter>>,
    files: Vec<Attachment>,
    folder: Option<PathBuf>,
    /// Title, organisation, deadline, subject line, the page to apply on.
    fields: [Entity<InputState>; 5],
    /// The advert, the recipient's address block, notes.
    areas: [Entity<TextareaState>; 3],
    editing: bool,
    kind: usize,
    status: usize,
    /// The form as it was opened or saved.
    clean: ApplicationInput,
    asking: Unsaved,
    export: Option<(Entity<ExportSheet>, Subscription)>,
    _quit: Subscription,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for ApplicationPage {}

impl Page for ApplicationPage {
    fn read_again(&mut self, _: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        if cv::application(&db(cx), self.id).is_err() {
            return false;
        }
        self.problem = None;
        self.load(cx);
        true
    }
}

/// What can happen next to an application: the button's words and the status it sets.
fn next_status(status: &str) -> &'static [(&'static str, &'static str)] {
    match status {
        "planning" | "drafting" => &[("Mark submitted", "submitted")],
        "submitted" => &[
            ("Successful", "successful"),
            ("Unsuccessful", "unsuccessful"),
        ],
        _ => &[],
    }
}

impl ApplicationPage {
    pub fn new(id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fields = [
            "Title",
            "Organisation",
            "Deadline, e.g. 11 Dec or 2026-12-11 17:00",
            "Subject line; blank prints \u{201c}Application for\u{201d} and the title",
            "The page to apply on, e.g. https://careers.example.com",
        ]
        .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)));
        let areas = [
            "Paste the advert: what they ask for",
            "The cover letter's address block, one line each",
            "Notes for yourself: interview, contacts, what is still missing",
        ]
        .map(|ph| crate::form::area(ph, window, cx));
        guard(cx, Self::leaving);
        let mut me = Self {
            id,
            app: None,
            found: Match::default(),
            ticked: HashSet::new(),
            show_unrelated: false,
            whole_advert: false,
            show_missing: false,
            letters: Vec::new(),
            picking: None,
            files: Vec::new(),
            folder: None,
            fields,
            areas,
            editing: false,
            kind: 0,
            status: 0,
            clean: ApplicationInput::default(),
            asking: Unsaved::default(),
            export: None,
            _quit: cx.on_app_quit(|this, cx| {
                this.save_on_quit(cx);
                async {}
            }),
            problem: None,
            original: false,
        };
        me.load(cx);
        if std::env::var("BAGEL_OPEN").is_ok_and(|v| v.starts_with("export:")) {
            me.open_export(window, cx);
        }
        me
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let id = self.id;
        let r = (|| -> bagel_core::Result<()> {
            let app = cv::application(&conn, id)?;
            let keywords: Vec<String> =
                cv::advert_keywords(app.description.as_deref().unwrap_or_default())
                    .into_iter()
                    .filter(|k| !app.left_out.contains(k))
                    .collect();
            self.found = cv::match_records(&conn, &keywords)?;
            self.ticked = cv::application_entries(&conn, id)?.into_iter().collect();
            self.letters = cv::application_letters(&conn, id)?;
            self.files = cv::attachments(&conn, FileOwner::Application(id))?;
            self.folder = cv::application_folder(&conn, id)?;
            self.app = Some(app);
            Ok(())
        })();
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        cx.notify();
    }

    /// After a change: everything but the form is read again, also when part of it failed (one of
    /// several files).
    fn done(&mut self, r: bagel_core::Result<()>, _: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        self.load(cx);
        if let Err(e) = r {
            self.problem = Some(e.into());
        }
        cx.emit(Nav::Changed);
        cx.notify();
    }

    /// Leaves words out of the match, or puts them all back with an empty list.
    fn leave_out(&mut self, words: &[String], window: &mut Window, cx: &mut Context<Self>) {
        let r = cv::set_left_out(&db(cx), self.id, words);
        self.done(r, window, cx);
    }

    fn set_status(&mut self, status: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id;
        let r = crate::undo::record("Status changed", cx, |conn| {
            cv::set_application_status(conn, id, status)
        });
        self.done(r, window, cx);
    }

    fn save_to_cv(&mut self, cx: &mut Context<Self>) {
        match cv::save_application(&db(cx), self.id) {
            Ok(entry) => {
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Cv(CvAt::Record(entry))));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// Ticks exactly these records, with Undo.
    fn tick(&mut self, ids: &[i64], window: &mut Window, cx: &mut Context<Self>) {
        let (id, before) = (self.id, self.ticked.iter().copied().collect::<Vec<_>>());
        let r = cv::include_entries(&db(cx), id, ids);
        if r.is_ok() {
            crate::undo::offer("Ticks changed", cx, move |conn| {
                cv::include_entries(conn, id, &before).map(|()| None)
            });
        }
        self.done(r, window, cx);
    }

    fn open_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the export reads what is saved, so save the form first
        if !self.leave(window, cx) {
            return;
        }
        self.editing = false;
        let sheet = cx.new(|cx| ExportSheet::new(Some(self.id), window, cx));
        let closed = cx.subscribe(&sheet, |this, sheet, e: &super::cv::Closed, cx| {
            this.export = None;
            if e.0 {
                this.load(cx);
                cx.emit(Nav::Changed);
                ExportSheet::say_and_open(&sheet, cx);
            }
            cx.notify();
        });
        self.export = Some((sheet, closed));
        cx.notify();
    }

    fn duplicate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        match cv::duplicate_application(&db(cx), self.id) {
            Ok(id) => {
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Application(id)));
            }
            Err(e) => self.problem = Some(e.into()),
        }
        cx.notify();
    }
}

impl Render for ApplicationPage {
    #[allow(clippy::too_many_lines)] // one screen's layout, read top to bottom
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.editing || self.export.is_some() || self.picking.is_some() {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        // below this the two columns are too narrow: stack them
        let narrow = window.viewport_size().width < px(1000.);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let Some(a) = self.app.clone() else {
            return main_column()
                .child(ui::muted("This application no longer exists.", &t))
                .when_some(self.problem.as_ref(), |m, p| {
                    m.child(ui::error_box("app-err", p, self.original, &t, toggle))
                })
                .into_any_element();
        };
        let detail = [Some(ui::kind_word(&a.kind)), a.organisation.clone()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(ui::badge_at(
                assets::ui_icon("award"),
                Hue::Magenta,
                36.,
                &t,
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(a.title.clone()),
                    )
                    .child(ui::muted(detail, &t).truncate()),
            )
            .children(a.url.clone().map(|url| {
                ui::ghost("a-page", Some("link"), "Open the page", &t)
                    .on_click(move |_, _, cx| cx.open_url(&url))
            }))
            .child(
                ui::ghost("a-edit", Some("pen"), "Edit", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_form(w, cx))),
            )
            .child(
                ui::ghost("a-copy", None, "Duplicate", &t).on_click(cx.listener(
                    |this, e, w, cx| {
                        // the copy's page has this button in the same place
                        if !second_click(e) {
                            this.duplicate(w, cx);
                        }
                    },
                )),
            );
        let now = chrono::Local::now().naive_local();
        let due = a
            .due
            .as_deref()
            .and_then(|d| chrono::NaiveDateTime::parse_from_str(d, "%Y-%m-%dT%H:%M").ok());
        let (word, hue) = status_tag(&a.status);
        let open = a.status == "planning" || a.status == "drafting";
        let tags = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .when_some(due, |d, due| {
                d.child(ui::tag(
                    due.format("%a %-d %b %Y").to_string() + &super::at_time(due),
                    None,
                    &t,
                ))
                .when(open && due >= now, |d| {
                    d.child(ui::tag(
                        match days_left(due, now).as_str() {
                            "Today" => "Due today".to_owned(),
                            "Tomorrow" => "Due tomorrow".to_owned(),
                            n => format!("{n} left"),
                        },
                        None,
                        &t,
                    ))
                })
                .when(open && due < now, |d| {
                    d.child(ui::tag("Past the deadline", Some(Hue::Red), &t))
                })
            })
            .when(due.is_none(), |d| d.child(ui::tag("No deadline", None, &t)))
            .child(ui::tag(word, hue, &t))
            .children(next_status(&a.status).iter().map(|&(label, status)| {
                ui::ghost(status, None, label, &t).on_click(cx.listener(move |this, e, w, cx| {
                    // the next buttons stand in the same place
                    if !second_click(e) {
                        this.set_status(status, w, cx);
                    }
                }))
            }))
            .when(a.status == "successful", |d| {
                d.child(
                    ui::ghost("a-to-cv", None, "Save as CV record", &t)
                        .on_click(cx.listener(|this, _, _, cx| this.save_to_cv(cx))),
                )
            })
            .child(div().flex_grow(1.))
            .child(
                ui::button("a-export", Some("spectrum"), "Export to Spectrum", &t)
                    .on_click(cx.listener(|this, _, w, cx| this.open_export(w, cx))),
            );
        let left = div()
            .when(!narrow, |d| d.flex_grow(1.25).flex_basis(px(0.)))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(ui::label("What they ask for", &t))
            .child(self.advert(&a, &t, cx))
            .child(self.records(&t, cx));
        let right = div()
            .when(!narrow, |d| d.flex_grow(1.).flex_basis(px(0.)))
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .when_some(a.notes.clone(), |d, notes| {
                d.child(ui::label("Notes", &t))
                    .child(ui::panel(&t).px(px(12.)).py(px(10.)).child(notes))
            })
            .child(self.letters_card(&t, cx))
            .child(ui::label(format!("Files · {}", self.files.len()), &t))
            .child(super::cv::files_panel(
                FileOwner::Application(self.id),
                &self.files,
                &t,
                window,
                cx,
                Self::done,
            ))
            .child(ui::label("Typeset in Spectrum", &t))
            .child(self.spectrum_card(&t, cx));
        let page = main_column()
            .id("application")
            .overflow_y_scroll()
            .gap(px(11.))
            .child(head)
            .when(self.editing, |m| m.child(self.form(&t, window, cx)))
            .child(tags)
            .child(
                div()
                    .flex()
                    .when(narrow, Styled::flex_col)
                    .when(!narrow, Styled::items_start)
                    .gap(px(14.))
                    .child(left)
                    .child(right),
            );
        let problem = self
            .problem
            .as_ref()
            .map(|p| ui::error_box("app-err", p, self.original, &t, toggle));
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(bar(2, true, problem, &t, cx.entity()))
            .child(div().flex_1().min_h_0().child(page))
            .when_some(
                self.export.as_ref().map(|(s, _)| s.clone()),
                gpui_kit::ParentElement::child,
            )
            .into_any_element()
    }
}
