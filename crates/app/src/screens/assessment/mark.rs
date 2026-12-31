//! The mark panel and the score logic.

use bagel_core::Error;
use bagel_core::courses::{self, Assessment, Course};
use bagel_core::grades::{self, Need};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{AssessmentPage, percent, trim};
use crate::screens::needed_percent;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

impl AssessmentPage {
    fn typed_score(&self, cx: &Context<Self>) -> Option<Result<f64, Error>> {
        let text = self.score.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return None;
        }
        let max = self.a.as_ref().map_or(100.0, |a| a.max_score);
        Some(grades::parse_score(&text, max))
    }

    /// A score typed but not saved; the field keeps a saved one.
    pub(super) fn score_unsaved(&self, cx: &Context<Self>) -> bool {
        match self.typed_score(cx) {
            None => false,
            Some(Ok(v)) => self.a.as_ref().and_then(|a| a.score) != Some(v),
            Some(Err(_)) => true,
        }
    }

    pub(super) fn save_score(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let r = match self.typed_score(cx) {
            None => return,
            Some(Err(e)) => Err(e),
            // the mark before may be written down nowhere else
            Some(Ok(v)) if self.a.as_ref().is_some_and(|a| a.score.is_some()) => {
                crate::undo::record("Mark changed", cx, |c| courses::set_score(c, id, Some(v)))
            }
            Some(Ok(v)) => courses::set_score(&db(cx), id, Some(v)),
        };
        self.done(r, cx);
    }

    #[allow(clippy::many_single_char_names)] // a, c, t, as in the rest of the screen
    pub(super) fn mark_panel(
        &self,
        a: &Assessment,
        c: &Course,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let conn = db(cx);
        let list = courses::assessments(&conn, c.id).unwrap_or_default();
        let standing = |score: Option<f64>| {
            let mut list = list.clone();
            if let Some(x) = list.iter_mut().find(|x| x.id == a.id) {
                x.score = score;
            }
            courses::standing_of(&list, c.target)
        };
        let on_the_rest = |need: Need, before: &str, after: &str| match need {
            Need::Percent(n) => format!(" {before} {} {after}", needed_percent(n)),
            Need::Reached => " That already reaches the target.".into(),
            Need::OutOfReach => " Full marks on the rest can't reach the target.".into(),
        };
        // the field keeps a saved score: that one is no trial
        let trial = self.typed_score(cx).filter(|_| self.score_unsaved(cx));
        let (title, detail) = match (a.score, trial) {
            (_, Some(Ok(v))) => {
                let s = standing(Some(v));
                (
                    format!(
                        "{} / {} would be {}",
                        trim(v),
                        trim(a.max_score),
                        percent(v / a.max_score * 100.0)
                    ),
                    format!(
                        "{} would stand at {} so far, {} of 100 banked.{}",
                        c.code,
                        s.so_far.map_or("–".into(), percent),
                        (s.banked * 10.0).round() / 10.0,
                        s.need().map_or_default(|n| on_the_rest(
                            n,
                            "You would need",
                            "on the rest."
                        ))
                    ),
                )
            }
            (Some(v), _) => (
                format!(
                    "Marked {} / {} ({})",
                    trim(v),
                    trim(a.max_score),
                    percent(v / a.max_score * 100.0)
                ),
                worth(a, c, &list),
            ),
            (None, _) => {
                let s = standing(None);
                (
                    "Not marked yet".into(),
                    format!(
                        "{}{}",
                        worth(a, c, &list),
                        s.need().map_or_default(|n| on_the_rest(
                            n,
                            "You need",
                            "across what is left."
                        ))
                    ),
                )
            }
        };
        let mut row = ui::row(t, true)
            // the detail is a sentence to read, so it wraps rather than truncating
            .child(
                div()
                    .flex_grow(1.)
                    .min_w_0()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(ui::muted(detail, t)),
            )
            .child(
                div()
                    .debug_selector(|| "score".into())
                    .w(px(88.))
                    .flex_none()
                    .child(Input::new(&self.score)),
            )
            .child(ui::muted(format!("/ {}", trim(a.max_score)), t).flex_none())
            .child(
                ui::button("save-score", None, "Save", t)
                    .on_click(cx.listener(|this, _, _, cx| this.save_score(cx))),
            );
        if a.score.is_some() {
            row = row.child(
                ui::ghost("clear-score", None, "Clear", t).on_click(cx.listener(
                    |this, _, w, cx| {
                        this.score.update(cx, |s, cx| s.set_value("", w, cx));
                        let r = this.a.as_ref().map(|a| a.id).map_or(Ok(()), |id| {
                            let clear = |c: &_| courses::set_score(c, id, None);
                            crate::undo::record("Mark cleared", cx, clear)
                        });
                        this.done(r, cx);
                    },
                )),
            );
        }
        ui::panel(t).child(row)
    }
}

/// "Counts 15% toward COMP1080.", or how a bonus or one of a group does.
fn worth(a: &Assessment, c: &Course, list: &[Assessment]) -> String {
    let (weight, code) = (a.weight, &c.code);
    if a.bonus {
        return format!("Adds up to {weight}% on top for {code}.");
    }
    let (Some(name), Some(keep)) = (&a.best_group, a.keep_best) else {
        return format!("Counts {weight}% toward {code}.");
    };
    let at = list.iter().position(|x| x.id == a.id);
    let out = a.score.is_some() && at.is_some_and(|i| !courses::counted(list)[i]);
    let now = if out { "Not one of them now. " } else { "" };
    format!("{now}Counts {weight}% toward {code} when among the best {keep} of {name}.")
}
