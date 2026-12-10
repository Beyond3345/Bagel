//! The course page's three tiles: so far, needed on the rest, banked, with a trial score.

use bagel_core::grades::{self, Standing};
use gpui_kit::{Context, Div, FontWeight, ParentElement as _, Styled as _, div, px};

use super::CoursePage;
use crate::screens::percent;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl CoursePage {
    /// Standing with the trial score in place, when one is typed.
    fn shown_standing(&self, cx: &Context<Self>) -> Option<(Standing, bool)> {
        let c = self.course.as_ref()?;
        let trial = self.trial.and_then(|id| {
            let v = self
                .trial_input
                .read(cx)
                .value()
                .trim()
                .parse::<f64>()
                .ok()?;
            Some((id, v))
        });
        match trial {
            Some((id, v)) => {
                let marks: Vec<_> = self
                    .list
                    .iter()
                    .map(|a| {
                        if a.id == id {
                            grades::Mark {
                                score: Some(v),
                                ..a.mark()
                            }
                        } else {
                            a.mark()
                        }
                    })
                    .collect();
                Some((grades::standing(&marks, c.target), true))
            }
            None => self.standing.as_ref().map(|s| (Standing { ..*s }, false)),
        }
    }

    pub(super) fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        if self.is_project() {
            return div();
        }
        let bands = bagel_core::study::bands(&db(cx)).unwrap_or_default();
        // often the only result a university gives: no marks needed
        if let Some(g) = self.course.as_ref().and_then(|c| c.grade.clone()) {
            let points = bands.iter().find(|b| b.grade == g).map_or_else(
                || "final mark".to_owned(),
                |b| format!("{:.1} points", b.points),
            );
            return div().flex().child(div().w(px(280.)).flex().child(tile(
                "Final grade",
                g,
                &points,
                t,
            )));
        }
        let Some((s, pretend)) = self.shown_standing(cx) else {
            return div();
        };
        let target = self.course.as_ref().and_then(|c| c.target);
        let marked = 100 - s.remaining;
        let note = if pretend {
            " · trying a score, not saved"
        } else {
            ""
        };
        div()
            .flex()
            .gap(px(14.))
            .child(tile(
                "So far",
                s.so_far.map_or("not yet".into(), percent),
                &format!("on {marked}% of the course{note}"),
                t,
            ))
            .child(tile(
                &format!("Needed on the remaining {}%", s.remaining),
                s.needed.map_or("–".into(), percent),
                &target.map_or("set a target to see this".into(), |tg| {
                    format!("to finish on {}", grades::target_label(tg, &bands))
                }),
                t,
            ))
            .child(tile(
                "Banked",
                format!("{} of 100", (s.banked * 10.0).round() / 10.0),
                "marks already secured",
                t,
            ))
    }
}

pub(super) fn trim(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

fn tile(label: &str, value: String, detail: &str, t: &BagelTheme) -> Div {
    ui::panel(t)
        .flex_1()
        .px(px(12.))
        .py(px(10.))
        .child(ui::muted(label.to_owned(), t))
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(ui::muted(detail.to_owned(), t))
}
