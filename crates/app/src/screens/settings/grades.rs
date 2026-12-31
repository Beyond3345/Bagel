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

    /// Shows the bands a sync round brought, once no band field is being typed in.
    pub(super) fn bring_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.bands_due && !self.typing_band(window, cx) {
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
        let typed = |e: &Entity<InputState>, was: f64| {
            let text = e.read(cx).value();
            let text = text.trim();
            (text != trim(was)).then(|| grades::parse_number(text.trim_end_matches('%')))
        };
        let r = match (typed(from, shown.from), typed(points, shown.points)) {
            (None, None) => {
                // put back as it was: a complaint about what was typed is over
                self.problem = None;
                return cx.notify();
            }
            (Some(None), _) | (_, Some(None)) => Err(bagel_core::Error::Rule(format!(
                "{grade}: type numbers, for example 85 and 4.0."
            ))),
            (f, p) => {
                let now = study::bands(&db(cx)).unwrap_or_default();
                let now = now.into_iter().find(|b| b.grade == grade);
                let mut band = now.unwrap_or_else(|| shown.clone());
                band.from = f.flatten().unwrap_or(band.from);
                band.points = p.flatten().unwrap_or(band.points);
                study::set_band(&db(cx), grade, band.from, band.points).map(|()| {
                    // what the fields show now, so typing the old number again saves it
                    let shown = &mut self.bands[i].0;
                    shown.from = f.flatten().unwrap_or(shown.from);
                    shown.points = p.flatten().unwrap_or(shown.points);
                })
            }
        };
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
