//! Settings › Courses and grades: the grade bands, edited to the university's handbook.

use std::fmt::Write as _;

use bagel_core::grades::{self, Band};
use bagel_core::study;
use gpui_kit::component::input::{Enter, Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Opt, SettingsPage, opt, trim};
use crate::form;
use crate::screens::cv::Left;
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// What is typed in a band's field and isn't a number.
struct NoNumber;

fn numbers(grade: &str) -> bagel_core::Error {
    bagel_core::Error::Rule(format!("{grade}: type numbers, for example 85 and 4.0."))
}

/// What a band's fields show at first.
fn shown(b: &Band) -> [String; 3] {
    [b.grade.clone(), trim(b.from), trim(b.points)]
}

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
        let bands = study::bands(&db(cx)).unwrap_or_default();
        self.bands = bands
            .into_iter()
            .map(|b| {
                let fields =
                    shown(&b).map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v)));
                for input in &fields {
                    let name = fields[0].clone();
                    self.subs.push(cx.subscribe_in(
                        input,
                        window,
                        move |this, _, e: &InputEvent, window, cx| {
                            if matches!(e, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                                this.save_band(&name, cx);
                                this.bring_bands(window, cx);
                            }
                        },
                    ));
                }
                (b, fields)
            })
            .collect();
    }

    /// The first band whose fields hold something Bagel refused, so it isn't saved.
    fn refused(&self, cx: &App) -> Option<usize> {
        let number = |f: &Entity<InputState>, was: f64| match typed(f, was, cx) {
            Ok(v) => v.is_none_or(|v| (v - was).abs() <= 1e-9),
            Err(NoNumber) => false,
        };
        let same = |(b, [name, from, points]): &(Band, [Entity<InputState>; 3])| {
            name.read(cx).value().trim() == b.grade
                && number(from, b.from)
                && number(points, b.points)
        };
        self.bands.iter().position(|b| !same(b))
    }

    /// Before another page replaces this one. The field that had the keyboard has been saved by
    /// now, or refused.
    pub(super) fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        let refused = self.refused(cx);
        let adding = form::values(&self.new_band, cx)
            .iter()
            .any(|v| !v.trim().is_empty());
        let typed = adding || self.before_typed(cx);
        cx.notify();
        if self.unsaved.may_close_if(refused.is_none() && !typed) {
            return Left::Unchanged;
        }
        self.pane = super::pane("Courses and grades");
        if let Some(name) = refused.map(|i| self.bands[i].1[0].clone()) {
            // says again what is wrong with it
            self.save_band(&name, cx);
        }
        Left::Stay
    }

    pub(super) fn discard_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unsaved.keep();
        self.problem = None;
        self.load_bands(window, cx);
        self.clear_new(window, cx);
        self.load_before(window, cx);
    }

    fn clear_new(&self, window: &mut Window, cx: &mut Context<Self>) {
        for input in &self.new_band {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    /// Shows what sync or Undo changed, once no field here is being typed in and none waits to
    /// be put right.
    pub(super) fn bring_bands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let bands = self.bands.iter().flat_map(|(_, f)| f);
        let typing = |f: &Entity<InputState>| f.focus_handle(cx).is_focused(window);
        if bands.chain(&self.before).any(typing) {
            return;
        }
        let shown = self.bands.iter().map(|(b, _)| b);
        let now = study::bands(&db(cx));
        if now.is_ok_and(|now| !now.iter().eq(shown)) && self.refused(cx).is_none() {
            self.load_bands(window, cx);
        }
        if self.before_was != Self::before_saved(cx) && !self.before_typed(cx) {
            self.load_before(window, cx);
        }
    }

    /// Saves what was typed in a band's fields; `name` is the first of them. A number left as it
    /// was shown isn't written: it may be older than one a sync round has brought since.
    fn save_band(&mut self, name: &Entity<InputState>, cx: &mut Context<Self>) {
        let Some(i) = self.bands.iter().position(|(_, f)| f[0] == *name) else {
            return; // the bands were loaded again since
        };
        let (shown, [_, from, points]) = self.bands[i].clone();
        let new = name.read(cx).value().trim().to_owned();
        let r = match (
            typed(&from, shown.from, cx),
            typed(&points, shown.points, cx),
        ) {
            (Ok(None), Ok(None)) if new == shown.grade => {
                // put back as it was: a complaint about what was typed is over
                self.problem = None;
                if self.refused(cx).is_none() {
                    self.unsaved.keep();
                }
                return cx.notify();
            }
            (Err(NoNumber), _) | (_, Err(NoNumber)) => Err(numbers(&shown.grade)),
            (Ok(f), Ok(p)) => (|| {
                let conn = db(cx);
                if new != shown.grade {
                    study::rename_band(&conn, &shown.grade, &new)?;
                    self.bands[i].0.grade.clone_from(&new);
                }
                if f.is_none() && p.is_none() {
                    return Ok(());
                }
                let now = study::bands(&conn).unwrap_or_default();
                let now = now.into_iter().find(|b| b.grade == new);
                let mut band = now.unwrap_or_else(|| shown.clone());
                band.from = f.unwrap_or(band.from);
                band.points = p.unwrap_or(band.points);
                study::set_band(&conn, &new, band.from, band.points)?;
                // what the fields show now, so typing the old number again saves it
                let shown = &mut self.bands[i].0;
                shown.from = f.unwrap_or(shown.from);
                shown.points = p.unwrap_or(shown.points);
                Ok(())
            })(),
        };
        if r.is_ok() && self.refused(cx).is_none() {
            self.unsaved.keep();
        }
        self.done(r, cx);
    }

    fn add_band(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [name, from, points] = self
            .new_band
            .clone()
            .map(|i| i.read(cx).value().to_string());
        let number = |s: &str| grades::parse_number(s.trim().trim_end_matches('%'));
        let r = match (number(&from), number(&points)) {
            _ if name.trim().is_empty() => Err(bagel_core::Error::Rule(
                "Enter the grade, its lowest mark and its points.".into(),
            )),
            (Some(from), Some(points)) => study::add_band(&db(cx), &name, from, points),
            _ => Err(numbers(name.trim())),
        };
        if r.is_ok() {
            self.clear_new(window, cx);
            // ready for the next one
            self.new_band[0].update(cx, |s, cx| s.focus(window, cx));
        }
        self.done(r, cx);
    }

    /// What happens to final grades without this one.
    fn without(grade: &str, cx: &App) -> bagel_core::Result<Vec<grades::Changed>> {
        let conn = db(cx);
        let mut left = study::bands(&conn)?;
        left.retain(|b| b.grade != grade);
        let mut changed = grades::scale_change(&conn, &left)?;
        // one that is in no average now either changes nothing
        changed.retain(|c| c.from.is_some());
        Ok(changed)
    }

    fn remove_band(&mut self, grade: &str, ask: bool, cx: &mut Context<Self>) {
        match Self::without(grade, cx) {
            Err(e) => return self.done(Err(e), cx),
            Ok(changed) if ask && !changed.is_empty() => {
                self.band_gone = Some(grade.to_owned());
                return cx.notify();
            }
            Ok(_) => {}
        }
        self.band_gone = None;
        let gone = |c: &_| study::remove_band(c, grade);
        let r = crate::undo::record("Grade removed", cx, gone);
        self.done(r, cx);
    }

    pub(super) fn band_options(&self, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let row = |[name, from, points]: &[Entity<InputState>; 3]| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().w(px(64.)).child(Input::new(name)))
                .child(ui::muted("from", t))
                .child(div().w(px(70.)).child(Input::new(from)))
                .child(ui::muted("% ·", t))
                .child(div().w(px(70.)).child(Input::new(points)))
                .child(ui::muted("points", t))
        };
        let rows = self.bands.iter().enumerate().map(|(i, (b, fields))| {
            let grade = b.grade.clone();
            row(fields).child(
                ui::icon_ghost(("band-x", i), "x", "Remove this grade", t).on_click(
                    cx.listener(move |this, _, _, cx| this.remove_band(&grade, true, cx)),
                ),
            )
        });
        let enter = cx.listener(|this, _: &Enter, window, cx| this.add_band(window, cx));
        let add = row(&self.new_band).on_action(enter).child(
            ui::ghost("band-add", Some("plus"), "Add grade", t)
                .on_click(cx.listener(|this, _, window, cx| this.add_band(window, cx))),
        );
        // edited one at a time, so a whole scale on the move is out of order for a while
        let wrong = grades::wrong_order(&study::bands(&db(cx)).unwrap_or_default());
        let grid = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .children(rows)
            .child(add)
            .children(wrong.map(|why| {
                ui::muted(format!("Check the bands: {why}."), t).text_color(t.hue(Hue::Amber).0)
            }));
        let about = "Each grade, its lowest percentage and its points, from your university's handbook. Saved when you leave a field.";
        let mut out = vec![Opt {
            stack: true,
            ..opt("Grade bands", about, grid)
        }];
        if let Some(grade) = self.band_gone.clone() {
            let changed = Self::without(&grade, cx).unwrap_or_default();
            let mut about =
                "These courses are left out of every average until you enter another final grade:"
                    .to_owned();
            for c in &changed {
                let _ = write!(about, "\n· {}, final {}", c.code, c.grade);
            }
            let buttons = div()
                .flex()
                .gap(px(6.))
                .child(
                    ui::ghost("band-keep", None, "Keep it", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.band_gone = None;
                            cx.notify();
                        },
                    )),
                )
                .child(ui::button("band-gone", None, "Remove", t).on_click(
                    cx.listener(move |this, _, _, cx| this.remove_band(&grade, false, cx)),
                ));
            out.push(opt("Remove a grade in use?", about, buttons));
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
                let [name, from, _] = page.bands[1].1.clone();
                let mut save =
                    |page: &mut SettingsPage, text: &'static str, cx: &mut Context<_>| {
                        from.update(cx, |i, cx| i.set_value(text, window, cx));
                        page.save_band(&name, cx);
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

    #[gpui_kit::test]
    fn grades_are_added_renamed_and_removed(cx: &mut TestAppContext) {
        let (_, mut window, _) = bagel(cx, "bands-more");
        window.update(|window, cx| {
            let page = cx.new(|cx| SettingsPage::new(window, cx));
            page.update(cx, |page, cx| {
                let type_in = |i: &Entity<InputState>,
                               text: &'static str,
                               window: &mut Window,
                               cx: &mut Context<SettingsPage>| {
                    i.update(cx, |i, cx| i.set_value(text, window, cx));
                };
                let names = |cx: &App| -> Vec<String> {
                    let bands = study::bands(&db(cx)).unwrap();
                    bands.into_iter().map(|b| b.grade).collect()
                };
                for (input, text) in page.new_band.clone().iter().zip(["A+", "97%", "4,3"]) {
                    type_in(input, text, window, cx);
                }
                assert!(page.leaving(window, cx) == Left::Stay, "typed, not added");
                page.add_band(window, cx);
                assert!(page.problem.is_none() && page.leaving(window, cx) == Left::Unchanged);
                assert_eq!(names(cx)[0], "A+");
                page.bring_bands(window, cx);
                let name = page.bands[0].1[0].clone();
                type_in(&name, "A*", window, cx);
                page.save_band(&name, cx);
                assert_eq!(names(cx)[0], "A*");

                // one that is a final grade asks first
                let conn = db(cx);
                let term = bagel_core::courses::terms(&conn).unwrap()[0].id;
                let course = bagel_core::courses::courses(&conn, term).unwrap()[0].id;
                bagel_core::courses::set_final_grade(&conn, course, Some("A*")).unwrap();
                page.remove_band("A*", true, cx);
                assert_eq!(names(cx)[0], "A*");
                page.remove_band("A*", false, cx);
                assert_eq!(names(cx)[0], "A");
                crate::undo::run(cx).unwrap().unwrap();
                page.bring_bands(window, cx);
                assert_eq!(page.bands[0].0.grade, "A*");

                let [credits, average] = page.before.clone();
                type_in(&credits, "60", window, cx);
                assert!(page.leaving(window, cx) == Left::Stay);
                page.save_before(window, cx);
                assert!(page.problem.is_some(), "no average yet");
                type_in(&average, "3.5", window, cx);
                page.save_before(window, cx);
                assert!(page.leaving(window, cx) == Left::Unchanged);
                assert!(study::before(&db(cx)).unwrap().unwrap().counts);
            });
        });
    }
}
