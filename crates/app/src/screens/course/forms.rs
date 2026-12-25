//! The add row, the edit panel and the pasted-table import, with their save logic.

use bagel_core::courses::{self, AssessmentInput, CourseInput, KINDS, PROJECT_KINDS};
use bagel_core::{Error, import};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursePage, Panel};
use crate::calendar::{self, CalendarState};
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;
use gpui_kit::prelude::FluentBuilder as _;

/// The add row's time until another is typed.
pub(super) const DUE_TIME: &str = "23:59";

impl CoursePage {
    /// Ready to type a new assessment ("Add assessment" in the palette).
    pub fn new_assessment(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.add[0].update(cx, |s, cx| s.focus(window, cx));
    }

    /// Whether anything is typed in the add row.
    pub(super) fn adding(&self, cx: &Context<Self>) -> bool {
        let empty = ["", "", "", DUE_TIME];
        (self.add.iter().zip(empty)).any(|(input, empty)| input.read(cx).value() != empty)
    }

    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, weight, date, time] = self
            .add
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let due = if date.is_empty() || date.contains(' ') || date.contains('T') || time.is_empty()
        {
            date
        } else {
            format!("{date} {time}")
        };
        let project = self.is_project();
        let kind = if project {
            "project"
        } else {
            self.kind
                .map_or_else(|| import::kind_from_title(&title), |k| KINDS[k])
        };
        let weight = if project {
            bagel_core::next::IMPORTANCE[self.importance].1.to_string()
        } else {
            weight
        };
        let r = weight
            .trim_end_matches('%')
            .parse::<u32>()
            .map_err(|_| Error::Rule("Enter the weight as a whole percentage, for example 15. Use 0 for work that does not count.".into()))
            .and_then(|weight| {
                let input = AssessmentInput { kind: kind.into(), title, weight, due, max_score: None };
                courses::add_assessment(&db(cx), self.id(), &input)
            })
            .map(|new| self.pulse = Some(new));
        let ok = r.is_ok();
        self.done(r, cx);
        if ok {
            self.kind = None;
            self.importance = 1;
            self.due_cal = None;
            for i in &self.add[..3] {
                i.update(cx, |s, cx| s.set_value("", window, cx));
            }
            self.add[3].update(cx, |s, cx| s.set_value(DUE_TIME, window, cx));
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        self.confirm_remove = None;
        self.project_kind = PROJECT_KINDS.iter().position(|k| *k == c.kind).unwrap_or(0);
        let values = [
            c.code,
            c.name,
            c.credits.to_string(),
            c.target.map_or_default(|t| t.to_string()),
            c.grade.unwrap_or_default(),
        ];
        for (input, v) in self.edit.iter().zip(values) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.panel = if self.panel == Panel::Edit {
            Panel::None
        } else {
            Panel::Edit
        };
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let [code, name, credits, target, grade] = self
            .edit
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let conn = db(cx);
        if c.is_project() {
            let input = CourseInput {
                code: PROJECT_KINDS[self.project_kind].into(),
                name,
                ..courses::input_of(&c)
            };
            let r = courses::update_course(&conn, c.id, &input);
            if r.is_ok() {
                self.panel = Panel::None;
            }
            return self.done(r, cx);
        }
        let _ = code.as_str();
        let r = (|| -> bagel_core::Result<()> {
            let credits = credits
                .parse::<u32>()
                .ok()
                .filter(|c| *c > 0)
                .ok_or_else(|| {
                    Error::Rule("Credits must be a whole number above 0, for example 3.".into())
                })?;
            let bands = bagel_core::study::bands(&conn).unwrap_or_default();
            let target = bagel_core::grades::parse_target(&target, &bands)?;
            courses::update_course(
                &conn,
                c.id,
                &CourseInput {
                    code,
                    name,
                    credits,
                    target,
                    icon: c.icon.clone(),
                    hue: c.hue.clone(),
                },
            )?;
            courses::set_final_grade(&conn, c.id, Some(grade.as_str()).filter(|g| !g.is_empty()))
        })();
        if r.is_ok() {
            self.panel = Panel::None;
        }
        self.done(r, cx);
    }

    pub(super) fn import_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value();
        let rows = import::parse_table(&text);
        let bad: Vec<String> = rows
            .iter()
            .filter_map(|r| r.as_ref().err().cloned())
            .collect();
        if let Some(first) = bad.first() {
            self.problem = Some(
                Error::Rule(format!(
                    "{} line(s) could not be read. The first: {first}",
                    bad.len()
                ))
                .into(),
            );
            return cx.notify();
        }
        let good: Vec<AssessmentInput> = rows.into_iter().filter_map(Result::ok).collect();
        let r = import::add_pasted(&db(cx), self.id(), &good).map(|n| {
            cx.emit(Nav::Say(
                format!("Added {n} assessments from the pasted table.").into(),
            ));
        });
        if r.is_ok() {
            self.panel = Panel::None;
            self.paste.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.done(r, cx);
    }

    pub(super) fn add_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let guess = import::kind_from_title(&self.add[0].read(cx).value());
        let selected = self
            .kind
            .unwrap_or_else(|| KINDS.iter().position(|k| *k == guess).unwrap_or(0));
        let words: Vec<String> = KINDS.iter().map(|k| ui::kind_word(k)).collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let project = self.is_project();
        ui::panel(t)
            .p(px(10.))
            .gap(px(8.))
            .map(|p| {
                if project {
                    let words = bagel_core::next::IMPORTANCE.map(|(w, _)| w);
                    p.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(ui::muted("Importance", t))
                            .child(ui::seg(
                                "importance",
                                &words,
                                self.importance,
                                t,
                                move |i, _, cx| {
                                    me.update(cx, |this, cx| {
                                        this.importance = i;
                                        cx.notify();
                                    });
                                },
                            )),
                    )
                } else {
                    p.child(ui::seg("kind", &words, selected, t, move |i, _, cx| {
                        me.update(cx, |this, cx| {
                            this.kind = Some(i);
                            cx.notify();
                        });
                    }))
                }
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_grow(1.)
                            .min_w(px(140.))
                            .child(Input::new(&self.add[0])),
                    )
                    .when(!project, |r| {
                        r.child(div().w(px(76.)).child(Input::new(&self.add[1])))
                    })
                    .child(div().w(px(128.)).child(Input::new(&self.add[2])))
                    .child(self.due_cal_button(t, cx))
                    .child(div().w(px(68.)).child(Input::new(&self.add[3])))
                    .child(
                        ui::button("add-a", Some("plus"), "Add", t)
                            .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
                    ),
            )
    }

    /// The calendar button beside the due date, with its popover when open.
    fn due_cal_button(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let due_text = self.add[2].read(cx).value().to_string();
        let selected_day = calendar::parse_date_prefix(&due_text);
        let cal_shift = cx.entity();
        let cal_pick = cx.entity();
        let open = self.due_cal.is_some();
        div()
            .relative()
            .child(calendar::button(
                "due-cal-btn",
                t,
                cx.listener(move |this, (), _, cx| {
                    this.due_cal = if open {
                        None
                    } else {
                        let text = this.add[2].read(cx).value().to_string();
                        Some(CalendarState::for_text(&text))
                    };
                    cx.notify();
                }),
            ))
            .when_some(self.due_cal, |d, cal| {
                let close = cx.entity();
                d.child(calendar::popover(
                    calendar::view(
                        "add-cal",
                        cal,
                        selected_day,
                        t,
                        move |delta, _, cx| {
                            cal_shift.update(cx, |this, cx| {
                                if let Some(c) = this.due_cal.as_mut() {
                                    c.shift(delta);
                                    cx.notify();
                                }
                            });
                        },
                        move |date, window, cx| {
                            cal_pick.update(cx, |this, cx| {
                                this.add[2].update(cx, |s, cx| {
                                    s.set_value(date.format("%Y-%m-%d").to_string(), window, cx);
                                });
                                this.due_cal = None;
                                cx.notify();
                            });
                        },
                    ),
                    move |_, cx| {
                        close.update(cx, |this, cx| {
                            this.due_cal = None;
                            cx.notify();
                        });
                    },
                ))
            })
    }

    /// "Remove course": straight away when it has no assessments, else a question first.
    fn remove_row(&self, label: &str, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let Some(n) = self.confirm_remove else {
            return div().child(
                ui::ghost("remove-c", None, label, t)
                    .on_click(cx.listener(|this, _, _, cx| this.remove(false, cx))),
            );
        };
        let what = if self.is_project() {
            "deadline"
        } else {
            "assessment"
        };
        let plural = if n == 1 { "" } else { "s" };
        let (red, _) = t.hue(crate::theme::Hue::Red);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .child(div().text_size(px(12.)).text_color(red).child(format!(
                "It has {n} {what}{plural}. They go too, with their {}links.",
                if self.is_project() { "" } else { "marks and " }
            )))
            .child(
                ui::button(
                    "remove-all",
                    None,
                    &format!("Remove with {n} {what}{plural}"),
                    t,
                )
                .on_click(cx.listener(|this, _, _, cx| this.remove(true, cx))),
            )
            .child(
                ui::ghost("remove-keep", None, "Keep it", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.confirm_remove = None;
                        cx.notify();
                    },
                )),
            )
    }

    fn project_edit_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let me = cx.entity();
        let words = ["Project", "Society", "Competition"];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_end()
                    .child(ui::field("Name", Input::new(&self.edit[1]), t).flex_grow(1.))
                    .child(ui::field(
                        "Kind",
                        ui::seg("pkind", &words, self.project_kind, t, move |i, _, cx| {
                            me.update(cx, |this, cx| {
                                this.project_kind = i;
                                cx.notify();
                            });
                        }),
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-c", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                    )
                    .child(
                        ui::ghost("cancel-c", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.panel = Panel::None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_grow(1.))
                    .child(self.remove_row("Remove", t, cx)),
            )
    }

    pub(super) fn edit_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        if self.is_project() {
            return self.project_edit_panel(t, cx);
        }
        let names = ["Code", "Name", "Credits", "Target (% / GPA)", "Final grade"];
        let widths = [110., 0., 70., 115., 90.];
        let has_folder = bagel_core::files::course_dir(&db(cx), self.id())
            .ok()
            .flatten()
            .is_some_and(|d| d.is_dir());
        let remove_label = if has_folder {
            "Remove course, folder to Trash"
        } else {
            "Remove course"
        };
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(
                div().flex().gap(px(8.)).items_end().children(self.edit.iter().zip(names).zip(widths).map(|((input, name), w)| {
                    let f = ui::field(name, Input::new(input), t);
                    if w > 0. { f.w(px(w)).flex_none() } else { f.flex_grow(1.) }
                })),
            )
            .child(ui::muted("Enter the final grade when the term is over (a letter such as B+, or the mark for WAM). GPA then uses it instead of the marks so far.", t))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(ui::button("save-c", Some("check"), "Save", t).on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))))
                    .child(ui::ghost("cancel-c", None, "Cancel", t).on_click(cx.listener(|this, _, _, cx| {
                        this.panel = Panel::None;
                        cx.notify();
                    })))
                    .child(div().flex_grow(1.))
                    .child(self.remove_row(remove_label, t, cx)),
            )
    }
}
