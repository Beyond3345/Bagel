//! First run: the user's terms with their own dates and exam periods, and the grading system.
//! Asked once; terms are edited later on the Courses page, the grading system and files in Settings.

mod terms;

use bagel_core::grades::Scale;
use bagel_core::{Error, courses, files, links, study};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use crate::form::{self, Unsaved};
use crate::screens::cv::{self, Left};
use crate::screens::{settings, term_input, term_texts};
use crate::shell::{Nav, Route, db, remember_pane};
use crate::theme::BagelTheme;
use crate::ui::{self, Problem};
use terms::Filled;

const MAX_TERMS: usize = 6;
const DATE_W: f32 = 108.;

/// One term row: name, starts, ends, exams from, exams to.
type Row = [Entity<InputState>; 5];

pub struct Setup {
    kind: usize,
    count: usize,
    rows: Vec<Row>,
    /// What `fill` last wrote in each row's name, start and end: a field that still holds it was
    /// not touched, so it may be filled again.
    filled: Vec<Filled>,
    /// The terms shown that Bagel already has, by row, and the year they belong to.
    ids: Vec<i64>,
    ids_year: String,
    scale: usize,
    /// Files organised in a University folder (this one), or linked where they are.
    organise: bool,
    folder: Option<std::path::PathBuf>,
    year: Entity<InputState>,
    problem: Option<Problem>,
    original: bool,
    /// Run again from Settings: the answers start from what Bagel has, and nothing is deleted.
    again: bool,
    unsaved: Unsaved,
    /// The rows and the grading system as `unsaved` has them: only a change to them is saved.
    opened: (Vec<Vec<String>>, usize),
}

impl EventEmitter<Nav> for Setup {}

impl Setup {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let year = cx.new(|cx| InputState::new(window, cx).default_value("Year 1"));
        let rows = (0..MAX_TERMS)
            .map(|_| {
                ["Name", "YYYY-MM-DD", "YYYY-MM-DD", "optional", "optional"]
                    .map(|ph| cx.new(|cx| InputState::new(window, cx).placeholder(ph)))
            })
            .collect();
        let mut s = Self {
            kind: 0,
            count: 4,
            rows,
            filled: vec![Filled::default(); MAX_TERMS],
            ids: Vec::new(),
            ids_year: String::new(),
            scale: 0,
            organise: false,
            folder: None,
            year,
            problem: None,
            original: false,
            again: false,
            unsaved: Unsaved::default(),
            opened: Default::default(),
        };
        s.fill(false, window, cx);
        s.settle(cx);
        cv::guard(cx, Self::leaving);
        s
    }

    /// Settings › Run setup again: the latest year's terms, the grading system and the folder as
    /// they are now, ready to change. Before the first run is finished it is the first run.
    pub fn again(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = Self::new(window, cx);
        let conn = db(cx);
        let Ok(Some(scale)) = study::scale(&conn) else {
            return s;
        };
        s.again = true;
        s.scale = Scale::ALL.iter().position(|x| *x == scale).unwrap_or(0);
        s.organise = files::organising(&conn).unwrap_or(false);
        s.folder = files::root(&conn).ok().flatten();
        let terms = courses::terms(&conn).unwrap_or_default();
        let Some(year) = courses::latest_year(&terms).map(str::to_owned) else {
            return s;
        };
        let these: Vec<_> = terms
            .iter()
            .filter(|t| t.year == year)
            .take(MAX_TERMS)
            .collect();
        s.kind = 2;
        s.count = these.len().max(1);
        s.ids = these.iter().map(|t| t.id).collect();
        s.ids_year.clone_from(&year);
        s.year
            .update(cx, |i, cx| i.set_value(year.clone(), window, cx));
        for (row, t) in s.rows.iter().zip(&these) {
            for (input, v) in row.iter().zip(term_texts(t).into_iter().skip(1)) {
                input.update(cx, |i, cx| i.set_value(v, window, cx));
            }
        }
        // the rows after them, for a term more
        s.fill(false, window, cx);
        s.settle(cx);
        s
    }

    fn answers(&self, cx: &App) -> Vec<String> {
        let mut v = form::values(self.rows[..self.terms()].as_flattened(), cx);
        v.push(self.year.read(cx).value().to_string());
        v.push(format!(
            "{} {} {:?}",
            self.scale, self.organise, self.folder
        ));
        v
    }

    /// The answers now are saved, or let go: leaving asks only about later changes.
    fn settle(&mut self, cx: &App) {
        self.unsaved = Unsaved::opened(self.answers(cx));
        let rows = self.rows.iter().map(|r| form::values(r, cx)).collect();
        self.opened = (rows, self.scale);
    }

    /// Before another page replaces this one.
    fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        let now = self.answers(cx);
        cx.notify();
        if self.unsaved.may_close(&now) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    /// Back to the answers it opened with.
    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        *self = if self.again {
            Self::again(window, cx)
        } else {
            Self::new(window, cx)
        };
    }

    /// How many terms the year has: two semesters, three trimesters, or the user's count.
    fn terms(&self) -> usize {
        match self.kind {
            0 => 2,
            1 => 3,
            _ => self.count,
        }
    }

    fn choose_folder(window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = paths.await else { return };
            this.update(cx, |this, cx| {
                this.folder = p.into_iter().next();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let year = self.year.read(cx).value().trim().to_string();
        let folder = match (self.organise, &self.folder) {
            (false, _) => Ok(None),
            (true, Some(f)) => Ok(Some(f.clone())),
            (true, None) => Err(Error::Rule(
                "Choose the University folder, or keep files linked where they are.".into(),
            )),
        };
        let terms = courses::terms(&db(cx)).unwrap_or_default();
        let result = folder.and_then(|folder| {
            self.rows[..self.terms()]
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let mut v = form::values(row, cx);
                    // a term Bagel has may be without dates (an imported folder has none)
                    let known = self.known(&year).get(i).filter(|_| self.again);
                    if let Some(t) = terms.iter().find(|t| Some(&t.id) == known) {
                        v = form::over(&self.opened.0[i], &v, term_texts(t)[1..].to_vec());
                    }
                    let t = term_input(&year, &v)?;
                    if known.is_none() && (t.starts.is_none() || t.ends.is_none()) {
                        return Err(Error::Rule(format!(
                            "Give {} a start and an end date.",
                            t.name
                        )));
                    }
                    Ok(t)
                })
                .collect::<bagel_core::Result<Vec<_>>>()
                .and_then(|terms| self.save_terms(terms, cx))
                .and_then(|()| match &folder {
                    Some(f) => {
                        let subs = files::subfolders(&db(cx))?;
                        files::turn_on(&db(cx), f, &subs)
                    }
                    None if self.again => files::turn_off(&db(cx)).map(|()| 0),
                    None => Ok(0),
                })
                .map(|left| (folder, links::left_behind(left)))
        });
        let go = |route, note: Option<String>| {
            note.map_or(Nav::Go(route), |n| Nav::GoSay(route, n.into()))
        };
        if result.is_ok() {
            self.settle(cx);
        }
        match result {
            // a folder that already has Y1T1-style terms: offer to read it next
            Ok((Some(f), note)) if !files::adopt::scan(&f).terms.is_empty() => {
                cx.emit(Nav::Changed);
                cx.emit(go(Route::ImportFolder, note));
            }
            Ok((_, note)) if self.again => {
                cx.emit(Nav::Changed);
                cx.emit(go(Route::Settings, note));
            }
            Ok((_, note)) => cx.emit(go(Route::Today, note)),
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    /// For someone who has Bagel elsewhere: nothing below needs answering then.
    fn returning(t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let open = |id, icon, label, pane| {
            ui::button(id, Some(icon), label, t).on_click(cx.listener(move |_, _, _, cx| {
                remember_pane(settings::pane(pane), cx);
                cx.emit(Nav::Go(Route::Settings));
            }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(t.subtle)
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("I already use Bagel"),
                    )
                    .child(ui::muted("Bring your courses and grades here instead.", t)),
            )
            .child(open(
                "first-restore",
                "folder",
                "Restore a backup",
                "Backup",
            ))
            .child(open("first-join", "sync", "Join my other computer", "Sync"))
    }

    fn files_field(&self, t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let me = cx.entity();
        div().flex().flex_col().gap(px(8.)).child(ui::field(
                "Your files",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::seg("organise", &["Linked where they are", "Organised in a University folder"], usize::from(self.organise), t, move |i, _, cx| me.update(cx, |s, cx| { s.organise = i == 1; cx.notify(); })))
                    .when(self.organise, |d| {
                        d.child(
                            ui::ghost("uni-folder", Some("folder"), "Choose folder", t)
                                .on_click(cx.listener(|_, _, w, cx| Self::choose_folder(w, cx))),
                        )
                        .child(ui::muted(
                            self.folder.as_deref().map_or_else(
                                || "Pick a folder inside OneDrive or another sync drive.".to_owned(),
                                crate::screens::files::short_path,
                            ),
                            t,
                        ))
                    }),
                t,
            ))
            .when(self.organise, |c| {
                c.child(ui::muted(
                    "Bagel makes a folder per term and course (Y1T2 › COMP1080ABC › Lectures, Tutorials, Assignments, Labs). Plain files any computer can open; your grades stay in Bagel's encrypted data. If the folder already has term folders like Y1T1, Bagel offers to import them next.",
                    t,
                ))
            })
    }

    fn term_rows(&self, t: &BagelTheme) -> gpui_kit::Div {
        let cell = |el: gpui_kit::Div, i: usize| {
            if i == 0 {
                el.flex_grow(1.).min_w(px(90.))
            } else {
                el.w(px(DATE_W)).flex_none()
            }
        };
        let head = div().flex().gap(px(6.)).children(
            ["Name", "Starts", "Ends", "Exams from", "Exams to"]
                .into_iter()
                .enumerate()
                .map(|(i, l)| {
                    let l = div()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(t.faint)
                        .child(l);
                    cell(l, i)
                }),
        );
        div().flex().flex_col().gap(px(6.)).child(head).children(
            self.rows[..self.terms()].iter().map(|row| {
                div().flex().gap(px(6.)).children(
                    row.iter()
                        .enumerate()
                        .map(|(i, input)| cell(div().child(Input::new(input)), i)),
                )
            }),
        )
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shell::busy(cx);
        let t = ui::theme(cx);
        let me = cx.entity();
        let pick = |set: fn(&mut Self, usize, &mut Window, &mut Context<Self>)| {
            let me = me.clone();
            move |i, window: &mut Window, cx: &mut App| {
                me.update(cx, |this, cx| {
                    set(this, i, window, cx);
                    cx.notify();
                });
            }
        };
        let toggle = {
            let me = me.clone();
            move |_: &mut Window, cx: &mut App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        let kind = ui::seg(
            "cal",
            &["Semesters", "Trimesters", "My own"],
            self.kind,
            &t,
            pick(|s, i, w, cx| {
                s.kind = i;
                s.fill(false, w, cx);
            }),
        );
        let count = ui::seg(
            "count",
            &["1", "2", "3", "4", "5", "6"],
            self.count - 1,
            &t,
            pick(|s, i, w, cx| {
                s.count = i + 1;
                s.fill(false, w, cx);
            }),
        );
        let card = ui::panel(&t)
            .w(px(680.))
            .max_w_full()
            .p(px(20.))
            .gap(px(16.))
            .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(if self.again { "Setup again" } else { "Welcome to Bagel" }))
            .child(ui::muted(
                if self.again {
                    "Change the terms, the grading system or the folder. A term you rename or re-date keeps its courses and marks. Another name for the year adds that year's terms. Nothing is deleted."
                } else {
                    "Enter this year's terms as your university sets them. You can rename or re-date them later on the Courses page."
                },
                &t,
            ))
            .when(!self.again, |c| c.child(Self::returning(&t, cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.))
                    .child(ui::field("Your terms", kind, &t))
                    .when(self.kind == 2, |c| c.child(ui::field("How many", count, &t)))
                    .child(ui::field("This year is called", div().w(px(140.)).child(Input::new(&self.year)), &t)),
            )
            .child(self.term_rows(&t))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_grow(1.).min_w_0().child(ui::muted(
                        "Dates are YYYY-MM-DD. Exam dates are optional and must fall inside the term.",
                        &t,
                    )))
                    .child(
                        ui::ghost("refill", Some("sync"), "Space out from the first start", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.fill(true, w, cx))),
                    ),
            )
            .child(ui::field(
                "Grades",
                div().flex().child(ui::seg("scale", &["4.0 GPA", "4.3 GPA", "7-point GPA", "WAM"], self.scale, &t, pick(|s, i, _, _| s.scale = i))),
                &t,
            ))
            // what a change does to the final grades, as Settings asks before it
            .when(self.again && study::scale(&db(cx)).ok().flatten() != Some(Scale::ALL[self.scale]), |c| {
                c.child(ui::muted(settings::scale_question(Scale::ALL[self.scale], cx), &t))
            })
            .child(self.files_field(&t, cx))
            .when_some(self.problem.as_ref(), |c, p| c.child(ui::error_box("setup-err", p, self.original, &t, toggle)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(self.again, |r| {
                        r.child(ui::ghost("cancel-setup", None, "Cancel", &t).on_click(cx.listener(|this, _, _, cx| {
                            this.settle(cx);
                            cx.emit(Nav::Go(Route::Settings));
                        })))
                    })
                    .child(
                        ui::button("start", Some("check"), if self.again { "Save" } else { "Start" }, &t).on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    ),
            );
        let page = div().id("setup").size_full().overflow_y_scroll().child(
            div()
                .min_h_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(card),
        );
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.unsaved.keep();
        self.unsaved.above(page, &t, Self::discard, keep, cx)
    }
}
