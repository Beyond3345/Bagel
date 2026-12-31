//! Today's work: what is overdue or took place, and what to do next.

use bagel_core::courses::{Assessment, Course};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Today;
use crate::screens::{days_left, due_text};
use crate::shell::{Nav, Route};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// How much of Do next shows before "Show all".
const SHOWN: usize = 8;

impl Today {
    /// "COMP1080 · Quiz · 10%", or "Kickstart · Deadline" for a project's; work of another term
    /// names that.
    fn detail(&self, code: &str, a: &Assessment, kind: bool) -> String {
        let course = self.courses.get(&a.course_id);
        let mut detail = if course.is_some_and(Course::is_project) {
            let (word, _) = bagel_core::next::IMPORTANCE[bagel_core::next::importance(a.weight)];
            format!("{code} · Deadline · {word}")
        } else if kind {
            format!("{code} · {} · {}%", ui::kind_word(&a.kind), a.weight)
        } else {
            format!("{code} · {}%", a.weight)
        };
        for more in [self.elsewhere.get(&a.course_id), self.steps.get(&a.id)] {
            detail.extend(more.into_iter().flat_map(|m| [" · ", m]));
        }
        detail
    }

    /// Late work in red, or exams and presentations that took place, which are never late.
    pub(super) fn behind(&self, past: bool, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (red, _) = t.hue(Hue::Red);
        let list = if past {
            &self.list.past
        } else {
            &self.list.overdue
        };
        let n = list.len();
        ui::panel(t).children(list.iter().enumerate().map(|(i, a)| {
            let (code, _, _) = self.identity(a.course_id);
            let project = (self.courses.get(&a.course_id)).is_some_and(Course::is_project);
            let id = a.id;
            let (glyph, colour, was) = if past {
                let glyph = crate::assets::course_icon(ui::kind_icon(&a.kind));
                (glyph, t.mute, "was on")
            } else {
                (crate::assets::ui_icon("alert"), red, "was due")
            };
            let was = (a.due_at()).map_or_default(|d| format!("{was} {}", due_text(d)));
            ui::row(t, i + 1 == n)
                .child(ui::icon(glyph, 15., colour))
                .child(open_title(
                    id,
                    &a.title,
                    self.detail(&code, a, false),
                    t,
                    cx,
                ))
                .child(div().text_size(px(11.5)).text_color(colour).child(was))
                .child(
                    ui::button(
                        ("submit", u64::try_from(id).unwrap_or_default()),
                        None,
                        if project || past {
                            "Mark done"
                        } else {
                            "Mark submitted"
                        },
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let done =
                            crate::screens::assessment::handin::set_status(id, "submitted", cx);
                        this.reload(cx);
                        if let Err(e) = done {
                            this.problem = Some(e.into());
                        }
                    })),
                )
        }))
    }

    pub(super) fn ranked(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let n = self.list.ranked.len();
        let shown = if self.all { n } else { n.min(SHOWN) };
        let mut p = ui::panel(t);
        if n == 0 {
            let text = if !self.list.overdue.is_empty() || !self.list.past.is_empty() {
                "Nothing else to come."
            } else if self.term.is_none() {
                "Nothing pending."
            } else {
                "Nothing pending in this term."
            };
            p = p.child(ui::row(t, true).child(ui::muted(text, t)));
        }
        let more = n > SHOWN;
        let rows = self.list.ranked.iter().take(shown).enumerate();
        p.children(rows.map(|(i, r)| {
            let a = &r.assessment;
            let (code, icon, hue) = self.identity(a.course_id);
            let due = a.due_at().unwrap_or(self.now);
            ui::row(t, i + 1 == n && !more)
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .text_size(px(11.5))
                        .font_weight(FontWeight::BOLD)
                        .text_color(t.faint)
                        .child((i + 1).to_string()),
                )
                .child(if self.pulse == Some(a.id) {
                    ui::badge_pop(&icon, hue, 24., format!("new-{}", a.id).into(), t)
                } else {
                    ui::badge(&icon, hue, 24., t)
                })
                .child(open_title(
                    a.id,
                    &a.title,
                    self.detail(&code, a, true),
                    t,
                    cx,
                ))
                .child(ui::tag(days_left(due, self.now), None, t))
                .child(
                    div()
                        .w(px(100.))
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(t.mute)
                        .child(due_text(due)),
                )
        }))
        .when(more, |p| {
            let text = if self.all {
                "Show fewer".to_owned()
            } else {
                format!("Show all {n}")
            };
            p.child(fold("all", text, t).on_click(cx.listener(|this, _, _, cx| {
                this.all = !this.all;
                cx.notify();
            })))
        })
    }
}

/// The last line of a list, which shows or hides the rest of it.
fn fold(id: &'static str, text: String, t: &BagelTheme) -> gpui_kit::Stateful<Div> {
    ui::press(ui::row(t, true).id(id), text.clone(), t)
        .min_h(px(32.))
        .py(px(4.))
        .cursor_pointer()
        .text_size(px(12.))
        .text_color(t.mute)
        .hover(|s| s.bg(t.subtle))
        .child(text)
}

/// A clickable title and detail that opens the assessment.
fn open_title(
    id: i64,
    title: &str,
    detail: String,
    t: &BagelTheme,
    cx: &mut Context<Today>,
) -> impl IntoElement + use<> {
    div()
        .id(("open", u64::try_from(id).unwrap_or_default()))
        .map(|d| ui::press(d, title.to_owned(), t))
        .flex_grow(1.)
        .min_w_0()
        .cursor_pointer()
        .child(ui::title_detail(title.to_owned(), detail, t))
        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(id)))))
}
