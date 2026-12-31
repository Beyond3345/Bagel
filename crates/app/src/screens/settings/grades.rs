//! Settings › Courses and grades: where terms are edited, the grading system (with a confirmation, since
//! every GPA is worked out again) and the bands, edited to the university's handbook.

use std::fmt::Write as _;

use bagel_core::grades::{self, Changed, Scale};
use bagel_core::study;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, FontWeight, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Opt, SettingsPage, opt, trim};
use crate::screens::cv::Left;
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// What changing to `scale` does to the final grades already entered, one course a line.
pub fn scale_question(scale: Scale, cx: &App) -> String {
    let bands = if scale == Scale::Wam {
        "WAM has no grade bands."
    } else {
        "The bands go back to the common ones for this system."
    };
    let same = format!("{bands} Every average is worked out again. Marks are not changed.");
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

/// What is typed in a band's field and isn't a number.
struct NoNumber;

/// The number typed in a band's field; `None` when it was left as it was shown.
fn typed(field: &Entity<InputState>, was: f64, cx: &App) -> Result<Option<f64>, NoNumber> {
    let text = field.read(cx).value();
    let text = text.trim();
    if text == trim(was) {
        return Ok(None);
    }
    let number = grades::parse_number(text.trim_end_matches('%'));
    number.map(Some).ok_or(NoNumber)
}

impl SettingsPage {
    pub(super) fn load_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.bands_due = false;
        let bands = study::bands(&db(cx)).unwrap_or_default();
        self.bands = bands
            .into_iter()
            .map(|b| {
                let from = cx.new(|cx| InputState::new(window, cx).default_value(trim(b.from)));
                let points = cx.new(|cx| InputState::new(window, cx).default_value(trim(b.points)));
                for input in [&from, &points] {
                    let grade = b.grade.clone();
                    let (f, p) = (from.clone(), points.clone());
                    self.subs.push(cx.subscribe_in(
                        input,
                        window,
                        move |this, _, e: &InputEvent, window, cx| {
                            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                                this.save_band(&grade, &f, &p, cx);
                                this.bring_bands(window, cx);
                            }
                        },
                    ));
                }
                (b, from, points)
            })
            .collect();
    }

    /// The first band whose fields hold something Bagel refused, so it isn't saved.
    fn refused(&self, cx: &App) -> Option<usize> {
        self.bands.iter().position(|(b, from, points)| {
            [(from, b.from), (points, b.points)]
                .iter()
                .any(|(e, was)| match typed(e, *was, cx) {
                    Ok(v) => v.is_some_and(|v| (v - was).abs() > 1e-9),
                    Err(NoNumber) => true,
                })
        })
    }

    /// Before another page replaces this one. The field that had the keyboard has been saved by
    /// now, or refused.
    pub(super) fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        let refused = self.refused(cx);
        cx.notify();
        if self.unsaved.may_close_if(refused.is_none()) {
            return Left::Unchanged;
        }
        if let Some((band, from, points)) = refused.map(|i| self.bands[i].clone()) {
            self.pane = super::pane("Courses and grades");
            // says again what is wrong with it
            self.save_band(&band.grade, &from, &points, cx);
        }
        Left::Stay
    }

    pub(super) fn discard_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unsaved.keep();
        self.problem = None;
        self.load_bands(window, cx);
    }

    /// Shows the bands a sync round brought, once no band field is being typed in and none waits
    /// to be put right.
    pub(super) fn bring_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bands_due && !self.typing_band(window, cx) && self.refused(cx).is_none() {
            self.load_bands(window, cx);
            cx.notify();
        }
    }

    fn typing_band(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.bands
            .iter()
            .flat_map(|(_, from, points)| [from, points])
            .any(|f| f.focus_handle(cx).is_focused(window))
    }

    /// Saves what was typed in a band's fields. A number left as it was shown isn't written: it
    /// may be older than one a sync round has brought since.
    fn save_band(
        &mut self,
        grade: &str,
        from: &Entity<InputState>,
        points: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) {
        let Some(i) = self.bands.iter().position(|(_, f, _)| f == from) else {
            return; // the bands were loaded again since
        };
        let shown = &self.bands[i].0;
        let r = match (typed(from, shown.from, cx), typed(points, shown.points, cx)) {
            (Ok(None), Ok(None)) => {
                // put back as it was: a complaint about what was typed is over
                self.problem = None;
                if self.refused(cx).is_none() {
                    self.unsaved.keep();
                }
                return cx.notify();
            }
            (Err(NoNumber), _) | (_, Err(NoNumber)) => Err(bagel_core::Error::Rule(format!(
                "{grade}: type numbers, for example 85 and 4.0."
            ))),
            (Ok(f), Ok(p)) => {
                let now = study::bands(&db(cx)).unwrap_or_default();
                let now = now.into_iter().find(|b| b.grade == grade);
                let mut band = now.unwrap_or_else(|| shown.clone());
                band.from = f.unwrap_or(band.from);
                band.points = p.unwrap_or(band.points);
                study::set_band(&db(cx), grade, band.from, band.points).map(|()| {
                    // what the fields show now, so typing the old number again saves it
                    let shown = &mut self.bands[i].0;
                    shown.from = f.unwrap_or(shown.from);
                    shown.points = p.unwrap_or(shown.points);
                })
            }
        };
        if r.is_ok() && self.refused(cx).is_none() {
            self.unsaved.keep();
        }
        self.done(r, cx);
    }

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
            // edited one at a time, so a whole scale on the move is out of order for a while
            let wrong = grades::wrong_order(&study::bands(&db(cx)).unwrap_or_default());
            let grid = grid.children(wrong.map(|why| {
                ui::muted(format!("Check the bands: {why}."), t).text_color(t.hue(Hue::Amber).0)
            }));
            out.push(Opt { stack: true, ..opt("Grade bands", "Each grade's lowest percentage and its points, from your university's handbook. Saved when you leave a field.", grid) });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root::quit_tests::bagel;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn a_refused_band_is_not_left_behind(cx: &mut TestAppContext) {
        let (_, mut window, _) = bagel(cx, "bands");
        window.update(|window, cx| {
            let page = cx.new(|cx| SettingsPage::new(window, cx));
            page.update(cx, |page, cx| {
                let (band, from, points) = page.bands[1].clone();
                let mut save =
                    |page: &mut SettingsPage, text: &'static str, cx: &mut Context<_>| {
                        from.update(cx, |i, cx| i.set_value(text, window, cx));
                        page.save_band(&band.grade, &from, &points, cx);
                        page.leaving(window, cx)
                    };
                for wrong in ["8o", "870"] {
                    assert!(save(page, wrong, cx) == Left::Stay, "{wrong}");
                    assert!(page.problem.is_some());
                }
                // read as every other mark is
                assert!(save(page, "87,5", cx) == Left::Unchanged);
                assert!(page.problem.is_none());
                let saved = study::bands(&db(cx)).unwrap();
                assert!(saved.iter().any(|b| (b.from - 87.5).abs() < 1e-9));
            });
        });
    }
}
