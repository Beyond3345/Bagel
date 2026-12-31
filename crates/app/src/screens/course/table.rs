//! The assessment table, one row per assessment.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{CoursePage, trim};
use crate::screens::day_month;
use crate::shell::{Nav, Route, Start};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

impl CoursePage {
    #[allow(clippy::too_many_lines)] // the table, column by column
    /// `narrow` drops the Kind column: the row's icon already shows the kind.
    /// A project's deadlines have no kind, weight or score: a Done toggle takes the score's place.
    pub(super) fn table(&self, narrow: bool, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let project = self.is_project();
        let (wide, narrow) = (!narrow, narrow || project);
        let th = |s: &'static str, w: f32| div().w(px(w)).flex_none().child(s);
        let head = div()
            .flex()
            .gap(px(10.))
            .px(px(12.))
            .py(px(7.))
            .border_b_1()
            .border_color(t.line)
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.faint)
            .child(div().w(px(18.)).flex_none())
            .child(
                div()
                    .flex_grow(1.)
                    .child(if project { "Deadline" } else { "Assessment" }),
            )
            .when(!narrow, |h| h.child(th("Kind", 86.)))
            .child(th(
                if project { "Importance" } else { "Weight" },
                if project { 80. } else { 62. },
            ))
            .child(th("Due", 124.))
            .child(th("Status", 86.))
            .child(
                div()
                    .w(px(if project { 84. } else { 70. }))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .child(if project { "" } else { "Score" }),
            );
        let n = self.list.len();
        let now = chrono::Local::now().naive_local();
        let mut p = ui::panel(t).child(head);
        if n == 0 {
            p = p.child(ui::row(t, true).child(ui::muted(
                if project {
                    "No deadlines yet. Add one below: a submission, a meeting, a competition round."
                } else {
                    "No assessments yet. Add one below, or paste the table from the course outline."
                },
                t,
            )));
        }
        let counted = bagel_core::courses::counted(&self.list);
        for (i, a) in self.list.iter().enumerate() {
            let id = a.id;
            let (status, hue) = match a.status.as_str() {
                "graded" => ("Graded", Some(Hue::Emerald)),
                "submitted" if project => ("Done", Some(Hue::Emerald)),
                "submitted" if a.takes_place() => ("Done", Some(Hue::Purple)),
                "submitted" => ("Submitted", Some(Hue::Purple)),
                // an exam sat isn't late
                _ if a.takes_place() && a.due_at().is_some_and(|d| d < now) => ("Past", None),
                _ if a.due_at().is_some_and(|d| d < now) => ("Overdue", Some(Hue::Red)),
                _ if a.due_at().is_some_and(|d| (d - now).num_days() < 7) => {
                    ("Pending", Some(Hue::Blue))
                }
                _ => ("Upcoming", None),
            };
            let due = a.due_at().map_or_else(
                || a.due.clone(),
                |d| {
                    if d.format("%H:%M").to_string() == "23:59" {
                        day_month(d.date())
                    } else {
                        format!("{} {}", day_month(d.date()), d.format("%H:%M"))
                    }
                },
            );
            let done = a.status != "pending";
            // the row opens the page too: for work that is due, one click less
            let near = !done && a.due_at().is_some_and(|d| (d - now).num_days() < 7);
            let graded = self.course.as_ref().is_some_and(|c| c.grade.is_some());
            let score: gpui_kit::AnyElement = match a.score {
                _ if project => ui::text_action(
                    ("done", u64::try_from(id).unwrap_or_default()),
                    if done { "Undo" } else { "Mark done" },
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let status = if done { "pending" } else { "submitted" };
                    let r = crate::screens::assessment::handin::set_status(id, status, cx);
                    this.pulse = Some(id);
                    cx.stop_propagation();
                    this.done(r, cx);
                }))
                .into_any_element(),
                Some(s) => div()
                    .child(format!("{} / {}", trim(s), trim(a.max_score)))
                    .into_any_element(),
                // a final grade with no released marks: nothing more is coming
                None if graded => div().text_color(t.mute).child("–").into_any_element(),
                None if let Some((_, input)) = self.trials.iter().find(|(a, _)| *a == id) => div()
                    .w(px(70.))
                    // the row opens the assessment: a click in the box must not reach it
                    .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(Input::new(input))
                    .into_any_element(),
                None => {
                    ui::text_action(("try", u64::try_from(id).unwrap_or_default()), "not yet", t)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.try_score(id, w, cx);
                            cx.stop_propagation();
                        }))
                        .into_any_element()
                }
            };
            p = p.child(
                div()
                    .id(("row", u64::try_from(id).unwrap_or_default()))
                    .map(|d| ui::press(d, a.title.clone(), t))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .child(
                        ui::row(t, i + 1 == n)
                            .child({
                                let icon = ui::icon(
                                    crate::assets::course_icon(ui::kind_icon(&a.kind)),
                                    15.,
                                    t.hue(ui::kind_hue(&a.kind)).0,
                                );
                                if self.pulse == Some(id) {
                                    crate::motion::pop(
                                        icon,
                                        gpui_kit::SharedString::from(format!(
                                            "pop-{id}-{}",
                                            a.status
                                        )),
                                    )
                                    .into_any_element()
                                } else {
                                    icon.into_any_element()
                                }
                            })
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(a.title.clone()),
                            )
                            .when(near && wide, |r| {
                                r.child(
                                    ui::text_action(
                                        ("hand-in", u64::try_from(id).unwrap_or_default()),
                                        "Hand in",
                                        t,
                                    )
                                    .flex_none()
                                    .on_click(cx.listener(
                                        move |_, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.emit(Nav::Start(
                                                Route::Assessment(id),
                                                Start::HandIn,
                                            ));
                                        },
                                    )),
                                )
                            })
                            .when(!narrow, |r| {
                                r.child(
                                    div()
                                        .w(px(86.))
                                        .flex_none()
                                        .text_color(t.mute)
                                        .child(ui::kind_word(&a.kind)),
                                )
                            })
                            .map(|r| {
                                if project {
                                    let (word, _) = bagel_core::next::IMPORTANCE
                                        [bagel_core::next::importance(a.weight)];
                                    r.child(
                                        div().w(px(80.)).flex_none().text_color(t.mute).child(word),
                                    )
                                } else {
                                    r.child(
                                        div()
                                            .w(px(62.))
                                            .flex_none()
                                            // a mark its group leaves out
                                            .when(a.score.is_some() && !counted[i], |d| {
                                                d.text_color(t.faint).line_through()
                                            })
                                            .child(format!(
                                                "{}{}%",
                                                if a.bonus { "+" } else { "" },
                                                a.weight
                                            )),
                                    )
                                }
                            })
                            .child(div().w(px(124.)).flex_none().text_color(t.mute).child(due))
                            .child(div().w(px(86.)).flex_none().child(ui::tag(status, hue, t)))
                            .child(
                                div()
                                    .w(px(if project { 84. } else { 70. }))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(score),
                            ),
                    )
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Assessment(id)))),
                    ),
            );
        }
        p
    }
}
