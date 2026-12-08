//! Settings › Courses and grades: the calendar, the grading system (with a confirmation, since
//! every GPA is worked out again) and the bands, edited to the university's handbook.

use bagel_core::calendar::{Calendar, YearStart};
use bagel_core::grades::Scale;
use bagel_core::study;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Entity, FontWeight, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Opt, SettingsPage, opt, trim};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl SettingsPage {
    pub(super) fn load_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bands = study::bands(&db(cx)).unwrap_or_default();
        self.bands = bands
            .into_iter()
            .map(|b| {
                let from = cx.new(|cx| InputState::new(window, cx).default_value(trim(b.from)));
                let points = cx.new(|cx| InputState::new(window, cx).default_value(trim(b.points)));
                for input in [&from, &points] {
                    let grade = b.grade.clone();
                    let (f, p) = (from.clone(), points.clone());
                    self.subs
                        .push(cx.subscribe(input, move |this, _, e: &InputEvent, cx| {
                            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                                this.save_band(&grade, &f, &p, cx);
                            }
                        }));
                }
                (b, from, points)
            })
            .collect();
    }

    fn save_band(
        &mut self,
        grade: &str,
        from: &Entity<InputState>,
        points: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) {
        let parse = |e: &Entity<InputState>| e.read(cx).value().trim().parse::<f64>().ok();
        let r = match (parse(from), parse(points)) {
            (Some(f), Some(p)) => study::set_band(&db(cx), grade, f, p),
            _ => Err(bagel_core::Error::Rule(format!(
                "{grade}: type numbers, for example 85 and 4.0."
            ))),
        };
        self.done(r, cx);
    }

    pub(super) fn grades(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let Ok(Some(s)) = study::study(&db(cx)) else {
            return vec![opt("Calendar", "Finish the first-run setup first.", div())];
        };
        let scale_i = Scale::ALL.iter().position(|x| *x == s.scale).unwrap_or(0);
        let mut out = vec![
            opt(
                "Calendar",
                "Two semesters or three trimesters a year. Terms you already have stay as they are.",
                ui::seg(
                    "calendar",
                    &["Semesters", "Trimesters"],
                    usize::from(s.calendar == Calendar::Trimester),
                    t,
                    Self::pick(cx, move |this, i, _, cx| {
                        let c = if i == 1 {
                            Calendar::Trimester
                        } else {
                            Calendar::Semester
                        };
                        let r = study::set_calendar(&db(cx), c, s.year_start);
                        this.done(r, cx);
                    }),
                ),
            ),
            opt(
                "Term 1 starts in",
                "The month your academic year begins.",
                ui::seg(
                    "year-start",
                    &["February", "September"],
                    usize::from(s.year_start == YearStart::September),
                    t,
                    Self::pick(cx, move |this, i, _, cx| {
                        let y = if i == 1 {
                            YearStart::September
                        } else {
                            YearStart::February
                        };
                        let r = study::set_calendar(&db(cx), s.calendar, y);
                        this.done(r, cx);
                    }),
                ),
            ),
            opt(
                "Grading system",
                "4.0 (A = 4.0), 4.3 (A+ = 4.3), the 7-point GPA (HD = 7), or WAM, the credit-weighted average mark.",
                ui::seg(
                    "scale",
                    &["4.0", "4.3", "7-point", "WAM"],
                    scale_i,
                    t,
                    Self::pick(cx, move |this, i, _, cx| {
                        let pick = Scale::ALL[i];
                        this.scale_pending = (pick != s.scale).then_some(pick);
                        cx.notify();
                    }),
                ),
            ),
        ];
        if let Some(p) = self.scale_pending {
            out.push(opt(
                "Change the grading system?",
                "The bands go back to the common ones for this system and every GPA is worked out again. Marks are not changed.",
                div()
                    .flex()
                    .gap(px(6.))
                    .child(ui::ghost("scale-cancel", None, "Cancel", t).on_click(cx.listener(|this, _, _, cx| {
                        this.scale_pending = None;
                        cx.notify();
                    })))
                    .child(ui::button("scale-ok", None, "Change", t).on_click(cx.listener(move |this, _, window, cx| {
                        let r = study::set_scale(&db(cx), p);
                        this.scale_pending = None;
                        this.load_bands(window, cx);
                        this.done(r, cx);
                    }))),
            ));
        }
        if !self.bands.is_empty() {
            let grid = div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(self.bands.iter().map(|(b, from, points)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .w(px(36.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(b.grade.clone()),
                        )
                        .child(ui::muted("from", t))
                        .child(div().w(px(70.)).child(Input::new(from)))
                        .child(ui::muted("% ·", t))
                        .child(div().w(px(60.)).child(Input::new(points)))
                        .child(ui::muted("points", t))
                }));
            out.push(Opt { stack: true, ..opt("Grade bands", "Each grade's lowest percentage and its points, from your university's handbook. Saved when you leave a field.", grid) });
        }
        out
    }
}
