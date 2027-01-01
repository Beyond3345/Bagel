//! The edit panel for an assessment and its save logic.

use bagel_core::Error;
use bagel_core::courses::{self, Assessment, AssessmentInput, KINDS};
use bagel_core::{cv, grades, steps};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::ref_sheet::RefSheet;
use super::{AssessmentPage, trim};
use crate::calendar::{self, CalendarState};
use crate::form::{self, Unsaved};
use crate::screens::cv::Left;
use crate::screens::files::HasFiles as _;
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

fn kind(a: &Assessment) -> usize {
    KINDS.iter().position(|k| *k == a.kind).unwrap_or(0)
}

/// The edit panel's fields for an assessment as it is saved.
fn texts(a: &Assessment) -> [String; 5] {
    let (date, time) = a
        .due
        .split_once('T')
        .or_else(|| a.due.split_once(' '))
        .unwrap_or((&a.due, "23:59"));
    [
        a.title.clone(),
        a.weight.to_string(),
        date.to_owned(),
        time.to_owned(),
        trim(a.max_score),
    ]
}

impl AssessmentPage {
    /// "Save as CV record": into a section of records whose title mentions projects, else the
    /// first section of records, else a new "Projects" section; then shows the record.
    pub(super) fn save_to_cv(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.a.as_ref().map(|a| a.id) else {
            return;
        };
        let conn = db(cx);
        let r = (|| {
            let sections: Vec<_> = cv::sections(&conn)?
                .into_iter()
                .filter(|s| s.kind == "entries")
                .collect();
            let section = match sections
                .iter()
                .find(|s| s.title.to_lowercase().contains("project"))
                .or(sections.first())
            {
                Some(s) => s.id,
                None => cv::add_section(&conn, "Projects", "entries", false)?,
            };
            cv::save_assessment(&conn, id, section)
        })();
        match r {
            Ok(entry) => {
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Cv(CvAt::Record(entry))));
            }
            Err(e) => self.fail(e, cx),
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        if self.edit.is_some() {
            self.close_edit(cx);
            return;
        }
        self.confirm_remove = false;
        self.importance = bagel_core::next::importance(a.weight);
        self.kind = kind(&a);
        self.counts.open(&a, window, cx);
        let values = texts(&a);
        let edit = values.map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v)));
        edit[0].update(cx, |s, cx| s.focus(window, cx));
        self.edit = Some(edit);
        self.unsaved = Unsaved::opened(self.in_edit(cx));
        self.edit_cal = None;
        cx.notify();
    }

    /// What the edit panel holds now.
    fn in_edit(&self, cx: &Context<Self>) -> Vec<String> {
        let mut v = (self.edit.as_ref()).map_or_default(|edit| form::values(edit, cx));
        v.extend([self.importance.to_string(), self.kind.to_string()]);
        v.extend(self.counts.texts(cx));
        v
    }

    /// Closes the edit panel, or asks when something in it isn't saved. `false` means it asks.
    fn close_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.in_edit(cx);
        let closes = self.edit.is_none() || self.unsaved.may_close(&now);
        self.edit_cal = None;
        if closes {
            if self.edit.take().is_some() {
                self.problem = None;
            }
        } else {
            // the page's children: the header, the panel
            self.scroll.scroll_to_item(1);
        }
        cx.notify();
        closes
    }

    /// Escape answers the innermost thing open.
    fn escape_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let calendar = self.edit_cal.take().is_some();
        if let (true, Some(edit)) = (calendar, &self.edit) {
            edit[2].update(cx, |s, cx| s.focus(window, cx));
        }
        if !calendar && !std::mem::take(&mut self.confirm_remove) {
            self.close_edit(cx);
        }
        cx.notify();
    }

    fn discard_edit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        self.problem = None;
        self.edit_cal = None;
        cx.notify();
    }

    /// Before another page replaces this one.
    pub(super) fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        // removed: there is nothing left to save into
        if self.a.is_none() {
            return Left::Unchanged;
        }
        self.save_step(false, cx);
        if self.step_edit.is_some() {
            // it couldn't be saved, and the page says why
            return Left::Stay;
        }
        // removed on another computer: there is nothing left to save them into
        if let Some(Err(e)) = self.keep_notes(cx)
            && (self.a.as_ref()).is_some_and(|a| courses::assessment(&db(cx), a.id).is_ok())
        {
            self.fail(e, cx);
            return Left::Stay;
        }
        let refs = self.ref_sheet.as_ref().map(|(s, _)| s.clone());
        if refs.is_some_and(|s| s.update(cx, RefSheet::asks)) || self.sheet_asks(cx) {
            return Left::Stay;
        }
        // nothing is lost with it, and it would cover a question on the page
        (self.ref_sheet, self.sheet) = (None, None);
        if !self.close_edit(cx) {
            return Left::Stay;
        }
        let unchanged = !self.loose_unsaved(cx);
        cx.notify();
        if self.loose.may_close_if(unchanged) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    /// A score or a new step typed but not saved.
    pub(super) fn loose_unsaved(&self, cx: &Context<Self>) -> bool {
        self.score_unsaved(cx) || !self.new_step.read(cx).value().trim().is_empty()
    }

    /// Saves the score, then the step; one that can't be saved holds back the other.
    pub(super) fn save_loose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.score_unsaved(cx) {
            self.save_score(cx);
        }
        if !self.score_unsaved(cx) && self.loose_unsaved(cx) {
            self.add_step(window, cx);
        }
    }

    /// Adds the step typed under the list.
    pub(super) fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.new_step.read(cx).value();
        let add = |a: &Assessment| steps::add_step(&db(cx), a.id, &text);
        let r = self.a.as_ref().map_or(Ok(0), add);
        if r.is_ok() {
            (self.new_step).update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.done(r.map(|_| ()), cx);
    }

    pub(super) fn discard_loose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.score, &self.new_step] {
            input.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.loose.keep();
    }

    fn save_edit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let (Some(a), true) = (self.a.clone(), self.edit.is_some()) else {
            return;
        };
        let a = match courses::assessment(&db(cx), a.id) {
            Ok(a) => a,
            Err(e) => return self.done(Err(e), cx),
        };
        let mut fresh = texts(&a).to_vec();
        fresh.push(bagel_core::next::importance(a.weight).to_string());
        fresh.push(kind(&a).to_string());
        fresh.extend(super::counts::texts(&a, cx));
        let v = self.unsaved.over(&self.in_edit(cx), fresh);
        let [
            title,
            weight,
            date,
            time,
            max,
            importance,
            kind,
            how,
            group,
            keep,
            with,
        ] = std::array::from_fn(|i| v.get(i).map_or_default(|v| v.trim().to_owned()));
        let at = |s: &str| s.parse::<usize>().unwrap_or_default();
        let project = self
            .course
            .as_ref()
            .is_some_and(courses::Course::is_project);
        let r = (|| -> bagel_core::Result<()> {
            let weight = if project {
                bagel_core::next::IMPORTANCE[at(&importance)].1
            } else {
                grades::parse_weight(&weight)?
            };
            let max = grades::parse_decimal(&max)
                .filter(|m| *m > 0.0)
                .ok_or_else(|| {
                    Error::Rule(
                        "The maximum score must be a number above 0, for example 100.".into(),
                    )
                })?;
            let counts = super::counts::read(&how, group, &keep, &with)?;
            courses::save_assessment(
                &db(cx),
                a.id,
                &AssessmentInput {
                    kind: if project {
                        a.kind
                    } else {
                        KINDS[at(&kind)].into()
                    },
                    title,
                    weight,
                    due: courses::due(&db(cx), a.course_id, &date, &time)?,
                    max_score: Some(max),
                },
                &counts,
            )
        })();
        if r.is_ok() {
            self.edit = None;
            self.edit_cal = None;
        }
        self.done(r, cx);
    }

    /// "Remove assessment", then a question that says what goes with it.
    fn remove_row(&self, project: bool, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let what = if project { "deadline" } else { "assessment" };
        if !self.confirm_remove {
            return div().child(
                ui::ghost("remove-a", None, &format!("Remove {what}"), t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm_remove = true;
                        cx.notify();
                    },
                )),
            );
        }
        let (red, _) = t.hue(crate::theme::Hue::Red);
        div()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(red)
                    .child(format!(
                        "Remove this {what}? Its steps{}, links{} go too.",
                        if project { "" } else { ", mark" },
                        if self.handin.info.handed.is_some() {
                            ", references and hand-in record"
                        } else {
                            " and references"
                        }
                    )),
            )
            .child(
                ui::button("remove-yes", None, "Remove", t)
                    .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
            )
            .child(
                ui::ghost("remove-keep", None, "Keep it", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm_remove = false;
                        cx.notify();
                    },
                )),
            )
    }

    #[allow(clippy::too_many_lines)] // the fields in one row, then the calendar
    pub(super) fn edit_panel(
        &self,
        edit: &[Entity<InputState>; 5],
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let due_text = edit[2].read(cx).value().to_string();
        let course_id = self.a.as_ref().map_or(0, |a| a.course_id);
        let open = self.edit_cal.is_some();
        let selected_day = courses::due_day(&db(cx), course_id, &due_text);
        let cal_shift = cx.entity();
        let cal_pick = cx.entity();
        let due_input = edit[2].clone();
        let project = self
            .course
            .as_ref()
            .is_some_and(courses::Course::is_project);
        let me = cx.entity();
        let words = bagel_core::next::IMPORTANCE.map(|(w, _)| w);
        let kinds = KINDS.map(ui::kind_word);
        let pick = cx.entity();
        form::keys(ui::panel(t), Self::save_edit, Self::escape_edit, cx)
            .p(px(12.))
            .gap(px(10.))
            .when(!project, |p| {
                p.child(ui::seg(
                    "edit-kind",
                    &kinds.each_ref().map(String::as_str),
                    self.kind,
                    t,
                    move |i, _, cx| {
                        pick.update(cx, |this, cx| {
                            this.kind = i;
                            cx.notify();
                        });
                    },
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .items_end()
                    .child(
                        ui::field("Title", Input::new(&edit[0]), t)
                            .flex_grow(1.)
                            .min_w(px(140.)),
                    )
                    .map(|r| {
                        if project {
                            r.child(ui::field(
                                "Importance",
                                ui::seg(
                                    "edit-importance",
                                    &words,
                                    self.importance,
                                    t,
                                    move |i, _, cx| {
                                        me.update(cx, |this, cx| {
                                            this.importance = i;
                                            cx.notify();
                                        });
                                    },
                                ),
                                t,
                            ))
                        } else {
                            r.child(
                                ui::field("Weight %", Input::new(&edit[1]), t)
                                    .w(px(76.))
                                    .flex_none(),
                            )
                        }
                    })
                    .child(
                        ui::field("Due date", Input::new(&edit[2]), t)
                            .w(px(124.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .relative()
                            .child(calendar::button(
                                "edit-cal-btn",
                                t,
                                cx.listener(move |this, (), _, cx| {
                                    this.edit_cal = if open {
                                        None
                                    } else {
                                        let text = due_input.read(cx).value().to_string();
                                        Some(CalendarState::for_due(&db(cx), course_id, &text))
                                    };
                                    cx.notify();
                                }),
                            ))
                            .when_some(self.edit_cal, |d, cal| {
                                let close = cx.entity();
                                d.child(calendar::popover(
                                    calendar::view(
                                        "edit-cal",
                                        cal,
                                        selected_day,
                                        t,
                                        move |delta, _, cx| {
                                            cal_shift.update(cx, |this, cx| {
                                                if let Some(c) = this.edit_cal.as_mut() {
                                                    c.shift(delta);
                                                    cx.notify();
                                                }
                                            });
                                        },
                                        move |date, window, cx| {
                                            cal_pick.update(cx, |this, cx| {
                                                if let Some(edit) = &this.edit {
                                                    edit[2].update(cx, |s, cx| {
                                                        s.set_value(
                                                            date.format("%Y-%m-%d").to_string(),
                                                            window,
                                                            cx,
                                                        );
                                                        // the calendar had the keyboard, and goes
                                                        s.focus(window, cx);
                                                    });
                                                }
                                                this.edit_cal = None;
                                                cx.notify();
                                            });
                                        },
                                    ),
                                    move |_, cx| {
                                        close.update(cx, |this, cx| {
                                            this.edit_cal = None;
                                            cx.notify();
                                        });
                                    },
                                ))
                            }),
                    )
                    .child(
                        ui::field("Time", Input::new(&edit[3]), t)
                            .w(px(70.))
                            .flex_none(),
                    )
                    .when(!project, |r| {
                        r.child(
                            ui::field("Out of", Input::new(&edit[4]), t)
                                .w(px(68.))
                                .flex_none(),
                        )
                    }),
            )
            .when(!project, |p| p.child(self.counts_view(t, cx)))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-a", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save_edit(w, cx))),
                    )
                    .child(
                        ui::ghost("cancel-a", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.discard_edit(w, cx))),
                    )
                    .child(div().flex_grow(1.))
                    .child(self.remove_row(project, t, cx)),
            )
            .children(
                self.unsaved
                    .question(t, Some(Self::save_edit), Self::discard_edit, cx),
            )
    }
}
