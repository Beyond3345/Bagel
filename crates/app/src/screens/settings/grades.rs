//! Settings › Courses and grades: where terms are edited, the grading system (with a confirmation, since
//! every GPA is worked out again), what the cumulative average counts, and the bands.

use std::fmt::Write as _;

use bagel_core::grades::{self, Changed, Scale};
use bagel_core::study;
use gpui_kit::{
    App, Context, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

/// What changing to `scale` does to the final grades already entered, one course a line.
pub fn scale_question(scale: Scale, cx: &App) -> String {
    let bands = if scale == Scale::Wam {
        "WAM has no grade bands."
    } else {
        "The bands go back to the common ones for this system."
    };
    let same = format!("{bands} Every average is worked out again. Marks are not changed.");
    let same = match study::before(&db(cx)) {
        Ok(Some(b)) if b.counts => {
            same + " The average from before Bagel is left out until you enter it in the new system."
        }
        _ => same,
    };
    match grades::scale_change(&db(cx), &scale.preset_bands()) {
        Ok(c) => same + &grade_changes(&c),
        Err(e) => format!("{same} Bagel couldn't check your final grades: {e}"),
    }
}

/// What another grading system does to final grades, one course a line; empty for nothing.
pub fn grade_changes(changed: &[Changed]) -> String {
    let points = |p: Option<f64>| p.map_or("nothing".to_owned(), |p| format!("{p:.1}"));
    let (out, moved): (Vec<&Changed>, Vec<&Changed>) = changed.iter().partition(|c| c.to.is_none());
    let mut text = String::new();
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

impl SettingsPage {
    pub(super) fn grades(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let Ok(Some(scale)) = study::scale(&db(cx)) else {
            return vec![opt("Terms", "Finish the first-run setup first.", div())];
        };
        let scale_i = Scale::ALL.iter().position(|x| *x == scale).unwrap_or(0);
        let mut out = vec![
            opt(
                "Terms",
                "Add, rename or re-date terms and their exam periods on the Courses page. A new year has the same terms, 52 weeks later.",
                ui::button("new-year", Some("cal"), "Start a new year", t).on_click(cx.listener(
                    |_, _, _, cx| {
                        use crate::shell::{Nav, Route, Start};
                        cx.emit(Nav::Start(Route::Setup, Start::NewYear));
                    },
                )),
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
        ];
        // the question takes the place of the switch, so that it is in view wherever that was
        out.push(if let Some(p) = self.scale_pending {
            opt(
                "Change the grading system?",
                scale_question(p, cx),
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
                                let conn = db(cx);
                                let old = study::scale(&conn).ok().flatten();
                                let bands = study::bands(&conn).unwrap_or_default();
                                let r = study::set_scale(&conn, p);
                                if let (Ok(()), Some(old)) = (&r, old) {
                                    crate::undo::offer("Grading system changed", cx, move |c| {
                                        study::put_back_scale(c, old, &bands).map(|()| None)
                                    });
                                }
                                this.scale_pending = None;
                                this.load_bands(window, cx);
                                this.done(r, cx);
                            },
                        )),
                    ),
            )
        } else {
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
            )
        });
        out.extend(self.averages(scale, t, cx));
        if !self.bands.is_empty() {
            out.extend(self.band_options(t, cx));
        }
        out
    }
}
