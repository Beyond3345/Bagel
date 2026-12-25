//! Settings › Courses and grades: where terms are edited, the grading system (with a confirmation, since
//! every GPA is worked out again) and the bands, edited to the university's handbook.

use std::fmt::Write as _;

use bagel_core::grades::{self, Changed, Scale};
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

    /// What changing to `scale` does to the final grades already entered, one course a line.
    fn scale_question(scale: Scale, cx: &Context<Self>) -> String {
        let bands = if scale == Scale::Wam {
            "WAM has no grade bands."
        } else {
            "The bands go back to the common ones for this system."
        };
        let same = format!("{bands} Every average is worked out again. Marks are not changed.");
        let changed = match grades::scale_change(&db(cx), scale) {
            Ok(c) if c.is_empty() => return same,
            Ok(c) => c,
            Err(e) => {
                return format!("{same} Bagel couldn't check your final grades: {e}");
            }
        };
        let points = |p: Option<f64>| p.map_or("nothing".to_owned(), |p| format!("{p:.1}"));
        let (out, moved): (Vec<&Changed>, Vec<&Changed>) =
            changed.iter().partition(|c| c.to.is_none());
        let mut text = same;
        if !out.is_empty() {
            text += "\nLeft out of the average until you enter a grade from the new system:";
            for c in out {
                let _ = write!(text, "\n· {}, final {}", c.code, c.grade);
            }
        }
        if !moved.is_empty() {
            text += "\nCounted with another value:";
            for c in moved {
                let _ = write!(
                    text,
                    "\n· {}, final {}: {} becomes {}",
                    c.code,
                    c.grade,
                    points(c.from),
                    points(c.to)
                );
            }
        }
        text
    }

    pub(super) fn grades(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let Ok(Some(scale)) = study::scale(&db(cx)) else {
            return vec![opt("Terms", "Finish the first-run setup first.", div())];
        };
        let scale_i = Scale::ALL.iter().position(|x| *x == scale).unwrap_or(0);
        let mut out = vec![
            opt(
                "Terms",
                "Add, rename or re-date terms and their exam periods on the Courses page.",
                div(),
            ),
            opt(
                "Setup",
                "The first-run questions again: terms, grading system and folder. Nothing is deleted.",
                ui::button("setup-again", Some("sync"), "Run setup again", t).on_click(
                    cx.listener(|_, _, _, cx| {
                        cx.emit(crate::shell::Nav::Go(crate::shell::Route::Setup));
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
                        this.scale_pending = (pick != scale).then_some(pick);
                        cx.notify();
                    }),
                ),
            ),
        ];
        if let Some(p) = self.scale_pending {
            out.push(opt(
                "Change the grading system?",
                Self::scale_question(p, cx),
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        ui::ghost("scale-cancel", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.scale_pending = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        ui::button("scale-ok", None, "Change", t).on_click(cx.listener(
                            move |this, _, window, cx| {
                                let r = study::set_scale(&db(cx), p);
                                this.scale_pending = None;
                                this.load_bands(window, cx);
                                this.done(r, cx);
                            },
                        )),
                    ),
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
