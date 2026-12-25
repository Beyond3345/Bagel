//! The course page's three tiles: so far, needed on the rest, banked, with a trial score.

use bagel_core::grades::{self, Need, Standing};
use gpui_kit::{Context, Div, FontWeight, ParentElement as _, Styled as _, div, px};

use super::CoursePage;
use crate::screens::percent;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl CoursePage {
    /// Standing with the trial score in place, when one is typed, and what to say about it.
    fn shown_standing(&self, cx: &Context<Self>) -> Option<(Standing, String)> {
        let c = self.course.as_ref()?;
        let typed = self.trial_input.read(cx).value().trim().to_owned();
        let trial = self
            .trial
            .and_then(|id| self.list.iter().find(|a| a.id == id))
            .filter(|_| !typed.is_empty())
            .map(|a| {
                let v = typed.parse::<f64>().ok();
                v.filter(|v| (0.0..=a.max_score).contains(v))
                    .map(|v| (a.id, v))
                    .ok_or(a.max_score)
            });
        match trial {
            Some(Err(max)) => self.standing.as_ref().map(|s| {
                (
                    Standing { ..*s },
                    format!(" · try a score from 0 to {}", trim(max)),
                )
            }),
            Some(Ok((id, v))) => {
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
                Some((
                    grades::standing(&marks, c.target),
                    " · trying a score, not saved".into(),
                ))
            }
            None => self
                .standing
                .as_ref()
                .map(|s| (Standing { ..*s }, String::new())),
        }
    }

    pub(super) fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        if self.is_project() {
            return div();
        }
        let bands = bagel_core::study::bands(&db(cx)).unwrap_or_default();
        // often the only result a university gives: no marks needed
        if let Some(g) = self.course.as_ref().and_then(|c| c.grade.clone()) {
            let points = match bands.iter().find(|b| b.grade == g) {
                Some(b) => format!("{:.1} points", b.points),
                None if g == grades::PASS => "earns its credits, not in the average".into(),
                None if g == grades::FAIL && bands.iter().any(|b| b.points <= 0.0) => {
                    "0 points, no credits".into()
                }
                None if grades::ungraded(&g) => "no credits, not in the average".into(),
                None => "final mark".into(),
            };
            return div().flex().child(div().w(px(280.)).flex().child(tile(
                "Final grade",
                g,
                &points,
                t,
            )));
        }
        let Some((s, note)) = self.shown_standing(cx) else {
            return div();
        };
        let target = self.course.as_ref().and_then(|c| c.target);
        let marked = grades::total([100.0, -s.remaining]);
        let goal = target.map_or("set a target to see this".into(), |tg| {
            format!("to finish on {}", grades::target_label(tg, &bands))
        });
        let (needed, goal) = match s.need() {
            None => ("–".into(), goal),
            Some(Need::Percent(n)) => (percent(n), goal),
            Some(Need::Reached) => (
                "Already reached".into(),
                goal.replacen("to finish on", "the marks so far secure", 1),
            ),
            Some(Need::OutOfReach) => (
                "Out of reach".into(),
                format!(
                    "full marks on the rest can't get {}",
                    goal.trim_start_matches("to finish on ")
                ),
            ),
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
                needed,
                &goal,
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
        .min_w_0() // or a long detail widens the tile instead of wrapping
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
