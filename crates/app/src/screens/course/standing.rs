//! The course page's three tiles: so far, needed on the rest, banked, with trial scores, and what each grade needs.

use bagel_core::courses;
use bagel_core::grades::{self, Band, Need, Standing};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, FontWeight, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::CoursePage;
use crate::screens::{needed_percent, percent};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl CoursePage {
    /// Opens a box for a pretend score on a "not yet" row, beside any already open.
    pub(super) fn try_score(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Score"));
        input.update(cx, |s, cx| s.focus(window, cx));
        self.subs
            .push(cx.subscribe(&input, |_, _, _: &InputEvent, cx| cx.notify()));
        self.trials.push((id, input));
        cx.notify();
    }

    /// Standing with the trial scores in place, when any is typed, and what to say about it.
    fn shown_standing(&self, cx: &Context<Self>) -> Option<(Standing, String)> {
        let c = self.course.as_ref()?;
        let (mut tried, mut wrong) = (0, None);
        let list: Vec<_> = self
            .list
            .iter()
            .map(|a| {
                let mut tried_on = a.clone();
                if let Some((_, input)) = self.trials.iter().find(|(id, _)| *id == a.id) {
                    let typed = input.read(cx).value();
                    if !typed.trim().is_empty() {
                        match grades::parse_score(&typed, a.max_score) {
                            Ok(v) => {
                                tried_on.score = Some(v);
                                tried += 1;
                            }
                            Err(_) => wrong = Some(a),
                        }
                    }
                }
                tried_on
            })
            .collect();
        let note = match (wrong, tried) {
            (Some(a), _) => format!(
                " · for {}, try a score from 0 to {}",
                a.title,
                trim(a.max_score)
            ),
            (None, 0) => String::new(),
            (None, 1) => " · trying a score, not saved".into(),
            (None, n) => format!(" · trying {n} scores, not saved"),
        };
        Some((courses::standing_of(&list, c.target), note))
    }

    /// Under the table while scores are being tried: the way back to the real ones.
    pub(super) fn trying(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        (!self.trials.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ui::muted(
                    "Scores you try are not saved. Click another \"not yet\" to try more.",
                    t,
                ))
                .child(
                    ui::text_action("trials-clear", "Clear them", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.trials.clear();
                            cx.notify();
                        },
                    )),
                )
        })
    }

    /// What each grade of the scale asks of the work still to be marked, trial scores included.
    pub(super) fn each_grade(
        &self,
        bands: &[Band],
        t: &BagelTheme,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let c = self.course.as_ref()?;
        if c.is_project() || c.grade.is_some() {
            return None;
        }
        let (s, _) = self.shown_standing(cx)?;
        let needs = grades::each_grade(&s, bands);
        if needs.is_empty() {
            return None;
        }
        let cells = needs.into_iter().map(|(b, need)| {
            let need = match need {
                Need::Percent(n) => needed_percent(n),
                Need::Reached => "reached".into(),
                Need::OutOfReach => "out of reach".into(),
            };
            div()
                .w(px(84.))
                .flex_none()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(b.grade.clone()),
                )
                .child(ui::muted(need, t))
        });
        Some(
            ui::panel(t)
                .px(px(12.))
                .py(px(10.))
                .gap(px(6.))
                .child(ui::muted(
                    format!("Needed on the remaining {}% for each grade", s.remaining),
                    t,
                ))
                .child(div().flex().flex_wrap().gap(px(8.)).children(cells)),
        )
    }

    pub(super) fn tiles(&self, t: &BagelTheme, cx: &Context<Self>) -> Div {
        if self.is_project() {
            return div();
        }
        let bands = bagel_core::study::bands(&db(cx)).unwrap_or_default();
        // often the only result a university gives: no marks needed
        if let Some(g) = self.course.as_ref().and_then(|c| c.grade.clone()) {
            let points = match bands.iter().find(|b| b.grade == g) {
                Some(b) => format!("{} points", grades::points(b.points)),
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
            Some(Need::Percent(n)) => (needed_percent(n), goal),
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
