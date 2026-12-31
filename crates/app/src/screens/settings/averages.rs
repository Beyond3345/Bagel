//! Settings › Courses and grades: what the cumulative average counts besides each course once.

use bagel_core::grades::Scale;
use bagel_core::study::{self, Retakes};
use gpui_kit::component::input::{Enter, Input};
use gpui_kit::{
    App, Context, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{Opt, SettingsPage, opt, trim};
use crate::form;
use crate::shell::db;
use crate::theme::{BagelTheme, Hue};
use crate::ui;

impl SettingsPage {
    /// The two fields as they are saved.
    pub(super) fn before_saved(cx: &App) -> Vec<String> {
        let b = study::before(&db(cx)).ok().flatten();
        b.map_or(vec![String::new(); 2], |b| {
            vec![trim(b.credits), number(b.average)]
        })
    }

    pub(super) fn load_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_was = Self::before_saved(cx);
        for (input, v) in self.before.iter().zip(self.before_was.clone()) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
    }

    pub(super) fn before_typed(&self, cx: &App) -> bool {
        form::values(&self.before, cx) != self.before_was
    }

    pub(super) fn save_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let v = form::values(&self.before, cx);
        let r = study::set_before(&db(cx), &v[0], &v[1]);
        if r.is_ok() {
            self.load_before(window, cx);
            self.unsaved.keep();
        }
        self.done(r, cx);
    }

    pub(super) fn averages(&self, scale: Scale, t: &BagelTheme, cx: &Context<Self>) -> Vec<Opt> {
        let word = scale.word();
        let conn = db(cx);
        let chosen = study::retakes(&conn).unwrap_or_default();
        let at = Retakes::ALL.iter().position(|r| *r == chosen).unwrap_or(0);
        let other = study::before(&conn)
            .ok()
            .flatten()
            .is_some_and(|b| !b.counts);
        let enter = cx.listener(|this, _: &Enter, window, cx| this.save_before(window, cx));
        let fields = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .on_action(enter)
            .child(div().w(px(80.)).child(Input::new(&self.before[0])))
            .child(ui::muted("credits ·", t))
            .child(div().w(px(80.)).child(Input::new(&self.before[1])))
            .child(ui::muted(word, t))
            .children(self.before_typed(cx).then(|| {
                ui::button("before-save", Some("check"), "Save", t)
                    .on_click(cx.listener(|this, _, window, cx| this.save_before(window, cx)))
            }));
        let fields = div().flex().flex_col().gap(px(4.)).child(fields).children(other.then(|| {
            ui::muted(
                format!("This average is from another grading system, so it isn't counted. Enter it as {word}."),
                t,
            )
            .text_color(t.hue(Hue::Amber).0)
        }));
        vec![
            opt(
                "Repeated courses",
                format!(
                    "Which attempts count in your cumulative {word}, by course code. Each term keeps its own."
                ),
                ui::seg(
                    "retakes",
                    &["All", "Latest", "Best"],
                    at,
                    t,
                    Self::pick(cx, |this, i, _, cx| {
                        let r = study::set_retakes(&db(cx), Retakes::ALL[i]);
                        this.done(r, cx);
                    }),
                ),
            ),
            Opt {
                stack: true,
                ..opt(
                    "Before Bagel",
                    format!(
                        "Credits you finished before using Bagel and your {word} for them, from your transcript. Leave out courses you enter here."
                    ),
                    fields,
                )
            },
        ]
    }
}

/// An average as it was typed: up to four decimals, since a transcript may give three.
fn number(v: f64) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}
