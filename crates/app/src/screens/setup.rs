//! First run: the user's terms with their own dates and exam periods, and the grading system.
//! Asked once; terms are edited later on the Courses page, the grading system and files in Settings.

use bagel_core::calendar::default_terms;
use bagel_core::grades::Scale;
use bagel_core::{Error, files, links, study};
use chrono::{Datelike, NaiveDate};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use crate::screens::{parse_date, term_input};
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui::{self, Problem};

const MAX_TERMS: usize = 6;
const DATE_W: f32 = 108.;

/// One term row: name, starts, ends, exams from, exams to.
type Row = [Entity<InputState>; 5];

pub struct Setup {
    kind: usize,
    count: usize,
    rows: Vec<Row>,
    scale: usize,
    /// Files organised in a University folder (this one), or linked where they are.
    organise: bool,
    folder: Option<std::path::PathBuf>,
    year: Entity<InputState>,
    problem: Option<Problem>,
    original: bool,
    /// Run again from Settings: the answers start from what Bagel has, and nothing is deleted.
    again: bool,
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
            scale: 0,
            organise: false,
            folder: None,
            year,
            problem: None,
            original: false,
            again: false,
        };
        s.fill(
            Some(default_start(chrono::Local::now().date_naive())),
            window,
            cx,
        );
        s
    }

    /// Settings › Run setup again: the latest year's terms, the grading system and the folder as
    /// they are now, ready to change.
    pub fn again(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut s = Self::new(window, cx);
        s.again = true;
        let conn = db(cx);
        if let Ok(Some(scale)) = study::scale(&conn) {
            s.scale = Scale::ALL.iter().position(|x| *x == scale).unwrap_or(0);
        }
        s.organise = files::organising(&conn).unwrap_or(false);
        s.folder = files::root(&conn).ok().flatten();
        let terms = bagel_core::courses::terms(&conn).unwrap_or_default();
        let Some(year) = terms.last().map(|t| t.year.clone()) else {
            return s;
        };
        let these: Vec<_> = terms
            .iter()
            .filter(|t| t.year == year)
            .take(MAX_TERMS)
            .collect();
        s.kind = 2;
        s.count = these.len().max(1);
        s.year
            .update(cx, |i, cx| i.set_value(year.clone(), window, cx));
        let opt = |d: Option<NaiveDate>| d.map_or_default(ymd);
        for (row, t) in s.rows.iter().zip(&these) {
            let values = [
                t.name.clone(),
                opt(t.starts),
                opt(t.ends),
                opt(t.exams.map(|e| e.0)),
                opt(t.exams.map(|e| e.1)),
            ];
            for (input, v) in row.iter().zip(values) {
                input.update(cx, |i, cx| i.set_value(v, window, cx));
            }
        }
        s
    }

    /// How many terms the year has: two semesters, three trimesters, or the user's count.
    fn terms(&self) -> usize {
        match self.kind {
            0 => 2,
            1 => 3,
            _ => self.count,
        }
    }

    /// Refills the shown rows' names and dates, back to back from `first` (or from the first
    /// row's start as typed). Exam dates are left as they are.
    fn fill(&mut self, first: Option<NaiveDate>, window: &mut Window, cx: &mut Context<Self>) {
        let typed = parse_date(&self.rows[0][1].read(cx).value()).ok().flatten();
        let today = chrono::Local::now().date_naive();
        let first = first.or(typed).unwrap_or_else(|| default_start(today));
        let word = ["Semester", "Trimester", "Term"][self.kind];
        let n = u32::try_from(self.terms()).unwrap_or(2);
        for (row, (name, s, e)) in self.rows.iter().zip(default_terms(word, n, first)) {
            for (input, v) in row.iter().zip([name, ymd(s), ymd(e)]) {
                input.update(cx, |i, cx| i.set_value(v, window, cx));
            }
        }
        cx.notify();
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
        let result = folder.and_then(|folder| {
            self.rows[..self.terms()]
                .iter()
                .map(|row| {
                    let v = row.clone().map(|i| i.read(cx).value().to_string());
                    let t = term_input(&year, &v)?;
                    if t.starts.is_none() || t.ends.is_none() {
                        return Err(Error::Rule(format!(
                            "Give {} a start and an end date.",
                            t.name
                        )));
                    }
                    Ok(t)
                })
                .collect::<bagel_core::Result<Vec<_>>>()
                .and_then(|terms| study::first_run(&db(cx), Scale::ALL[self.scale], &terms))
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

/// The first row's start before the user types one: the latest 1 February or 1 September.
fn default_start(today: NaiveDate) -> NaiveDate {
    let (y, m) = match today.month() {
        9.. => (today.year(), 9),
        2..=8 => (today.year(), 2),
        _ => (today.year() - 1, 9),
    };
    NaiveDate::from_ymd_opt(y, m, 1).unwrap_or(today)
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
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
                s.fill(None, w, cx);
            }),
        );
        let count = ui::seg(
            "count",
            &["1", "2", "3", "4", "5", "6"],
            self.count - 1,
            &t,
            pick(|s, i, w, cx| {
                s.count = i + 1;
                s.fill(None, w, cx);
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
                    "Change the terms, the grading system or the folder. A term with the same year and name gets the new dates; one with a new name is added. Nothing is deleted, and courses and marks stay as they are."
                } else {
                    "Enter this year's terms as your university sets them. You can rename or re-date them later on the Courses page."
                },
                &t,
            ))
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
                    .child(div().flex_grow(1.).child(ui::muted(
                        "Dates are YYYY-MM-DD. Exam dates are optional and must fall inside the term.",
                        &t,
                    )))
                    .child(
                        ui::ghost("refill", Some("sync"), "Space out from the first start", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.fill(None, w, cx))),
                    ),
            )
            .child(ui::field(
                "Grades",
                div().flex().child(ui::seg("scale", &["4.0 GPA", "4.3 GPA", "7-point GPA", "WAM"], self.scale, &t, pick(|s, i, _, _| s.scale = i))),
                &t,
            ))
            .child(self.files_field(&t, cx))
            .when_some(self.problem.as_ref(), |c, p| c.child(ui::error_box("setup-err", p, self.original, &t, toggle)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(self.again, |r| {
                        r.child(ui::ghost("cancel-setup", None, "Cancel", &t).on_click(cx.listener(|_, _, _, cx| cx.emit(Nav::Go(Route::Settings)))))
                    })
                    .child(
                        ui::button("start", Some("check"), if self.again { "Save" } else { "Start" }, &t).on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                    ),
            );
        div().id("setup").size_full().overflow_y_scroll().child(
            div()
                .min_h_full()
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .child(card),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_takes_both_or_no_exam_dates() {
        let row =
            |e1: &str, e2: &str| ["Term 1", "2027-01-11", "2027-03-26", e1, e2].map(String::from);
        let t = term_input("Year 1", &row("2027-03-15", "2027-03-26")).unwrap();
        assert_eq!(t.exams.map(|e| e.0.day()), Some(15));
        assert!(term_input("Year 1", &row("", "")).unwrap().exams.is_none());
        assert!(term_input("Year 1", &row("2027-03-15", "")).is_err());
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(default_start(d(2027, 1, 5)), d(2026, 9, 1));
        assert_eq!(default_start(d(2027, 3, 5)), d(2027, 2, 1));
    }
}
