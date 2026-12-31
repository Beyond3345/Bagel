//! The add row, the edit panel and the pasted-table import, with their save logic.

use bagel_core::courses::{self, AssessmentInput, Course, CourseInput, KINDS, PROJECT_KINDS};
use bagel_core::{Error, grades, import};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{CoursePage, Panel};
use crate::calendar::{self, CalendarState};
use crate::form;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;
use gpui_kit::prelude::FluentBuilder as _;

/// The add row's time until another is typed.
pub(super) const DUE_TIME: &str = "23:59";

fn project_kind(c: &Course) -> usize {
    PROJECT_KINDS.iter().position(|k| *k == c.kind).unwrap_or(0)
}

/// The edit panel's fields for a course as it is saved, then its place in `PROJECT_KINDS`.
fn texts(c: &Course) -> Vec<String> {
    vec![
        c.code.clone(),
        c.name.clone(),
        c.credits.to_string(),
        c.target.map_or_default(|t| t.to_string()),
        c.grade.clone().unwrap_or_default(),
        project_kind(c).to_string(),
    ]
}

impl CoursePage {
    /// Ready to type a new assessment ("Add assessment" in the palette).
    pub fn new_assessment(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.add[0].update(cx, |s, cx| s.focus(window, cx));
        // the add row is under the table: focusing it doesn't scroll there
        self.scroll.scroll_to_bottom();
    }

    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, weight, date, time] = self
            .add
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let project = self.is_project();
        let kind = if project {
            "project"
        } else {
            self.kind
                .map_or_else(|| import::kind_from_title(&title), |k| KINDS[k])
        };
        let r = (|| {
            let weight = if project {
                bagel_core::next::IMPORTANCE[self.importance].1
            } else {
                grades::parse_weight(&weight)?
            };
            let input = AssessmentInput {
                kind: kind.into(),
                title,
                weight,
                due: courses::due(&db(cx), self.id(), &date, &time)?,
                max_score: None,
            };
            courses::add_assessment(&db(cx), self.id(), &input)
        })()
        .map(|new| self.pulse = Some(new));
        let ok = r.is_ok();
        self.done(r, cx);
        if ok {
            self.clear_add(window, cx);
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let open = self.panel == Panel::Edit;
        if !self.close(cx) || open {
            return;
        }
        self.confirm_remove = None;
        self.moving = false;
        self.project_kind = project_kind(&c);
        for (input, v) in self.edit.iter().zip(texts(&c)) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.show(Panel::Edit, window, cx);
    }

    pub(super) fn save_edit(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let conn = db(cx);
        let c = match courses::course(&conn, c.id) {
            Ok(c) => c,
            Err(e) => return self.done(Err(e), cx),
        };
        let v = self.unsaved.over(&self.in_panel(cx), texts(&c));
        let [code, name, credits, target, grade] =
            std::array::from_fn(|i| v.get(i).map_or_default(|v| v.trim().to_owned()));
        if c.is_project() {
            let kind = v.get(5).and_then(|k| k.parse::<usize>().ok());
            let input = CourseInput {
                code: PROJECT_KINDS[kind.unwrap_or_default()].into(),
                name,
                ..courses::input_of(&c)
            };
            let r = courses::update_course(&conn, c.id, &input);
            if r.is_ok() {
                self.panel = Panel::None;
            }
            return self.done(r, cx);
        }
        let r = (|| -> bagel_core::Result<()> {
            let credits = grades::parse_credits(&credits)?;
            let bands = bagel_core::study::bands(&conn).unwrap_or_default();
            let target = grades::parse_target(&target, &bands)?;
            courses::save_course(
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
                Some(grade.as_str()),
            )
        })();
        if r.is_ok() {
            self.panel = Panel::None;
        }
        self.done(r, cx);
    }

    pub(super) fn import_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.paste.read(cx).value();
        let added = match import::add_table(&db(cx), self.id(), &text) {
            Ok(added) => added,
            Err(e) => return self.done(Err(e), cx),
        };
        let n = added.count;
        let s = if n == 1 { "" } else { "s" };
        let said = format!("Added {n} assessment{s} from the pasted table.");
        cx.emit(Nav::Say(said.clone().into()));
        self.panel = Panel::None;
        self.paste.update(cx, |s, cx| s.set_value("", window, cx));
        self.done(Ok(()), cx);
        // on the page, not only in the status bar: an unread time leaves an exam due at 23:59
        if !added.unused.is_empty() {
            self.fail(
                Error::Rule(format!(
                    "{said} Some cells were not used. Check these rows, and their due times:\n{}",
                    added.unused.join("\n")
                )),
                cx,
            );
        }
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
        let row = form::keys(ui::panel(t), Self::add, Self::escape_add, cx);
        row.p(px(10.))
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
                        r.child(div().w(px(88.)).child(Input::new(&self.add[1])))
                    })
                    .child(div().w(px(128.)).child(Input::new(&self.add[2])))
                    .child(self.due_cal_button(t, cx))
                    .child(div().w(px(68.)).child(Input::new(&self.add[3])))
                    .child(
                        ui::button("add-a", Some("plus"), "Add", t)
                            .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
                    ),
            )
            .children(
                self.adding
                    .question(t, Self::clear_add, |this, _, _| this.adding.keep(), cx)
                    // an open panel's question has buttons of the same names
                    .map(|q| div().id("add-question").child(q)),
            )
    }

    fn escape_add(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.due_cal = None;
        cx.notify();
    }

    /// The calendar button beside the due date, with its popover when open.
    fn due_cal_button(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let due_text = self.add[2].read(cx).value().to_string();
        let selected_day = courses::due_day(&db(cx), self.id(), &due_text);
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
                        Some(CalendarState::for_due(&db(cx), this.id(), &text))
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

    /// The first click on Remove: asks, saying what goes with it.
    fn ask_remove(&mut self, cx: &mut Context<Self>) {
        match courses::assessment_count(&db(cx), self.id()) {
            Ok(n) => self.confirm_remove = Some(n),
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let back = if self.is_project() {
            Route::Projects
        } else {
            Route::Courses
        };
        let (id, what) = (
            self.id(),
            if self.is_project() {
                "Project removed"
            } else {
                "Course removed"
            },
        );
        let gone = |c: &_| bagel_core::files::remove_course(c, id, true);
        match crate::undo::record(what, cx, gone) {
            Ok(note) => {
                self.course = None;
                cx.emit(Nav::Changed);
                cx.emit(note.map_or(Nav::Go(back), |n| Nav::GoSay(back, n.into())));
            }
            Err(e) => self.fail(e, cx),
        }
    }

    /// "Remove course", then a question that says what goes with it.
    fn remove_row(&self, label: &str, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let Some(n) = self.confirm_remove else {
            return div().child(
                ui::ghost("remove-c", None, label, t)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_remove(cx))),
            );
        };
        let what = if self.is_project() {
            "deadline"
        } else {
            "assessment"
        };
        let plural = if n == 1 { "" } else { "s" };
        let (red, _) = t.hue(crate::theme::Hue::Red);
        let (question, yes) = if n > 0 {
            (
                format!(
                    "{label}? Its {n} {what}{plural} and their {}links go too.",
                    if self.is_project() { "" } else { "marks and " }
                ),
                format!("Remove with {n} {what}{plural}"),
            )
        } else {
            (format!("{label}? Its links go too."), "Remove".to_owned())
        };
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
                    .child(question),
            )
            .child(
                ui::button("remove-all", None, &yes, t)
                    .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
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
                            .on_click(cx.listener(|this, _, w, cx| this.save_edit(w, cx))),
                    )
                    .child(
                        ui::ghost("cancel-c", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.discard(w, cx))),
                    )
                    .child(div().flex_grow(1.))
                    .child(self.archive_button(t, cx))
                    .child(self.remove_row("Remove", t, cx)),
            )
    }

    pub(super) fn edit_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        if self.is_project() {
            return self.project_edit_panel(t, cx);
        }
        let wam = bagel_core::study::scale(&db(cx)).ok().flatten() == Some(grades::Scale::Wam);
        let (target, last, about) = if wam {
            (
                "Target %",
                "Final mark",
                "Enter the final mark when the term is over, for example 78, or Pass, Fail or Withdrawn. The WAM then uses it instead of the marks so far.",
            )
        } else {
            (
                "Target (% / GPA)",
                "Final grade",
                "Enter the final grade when the term is over: a letter such as B+, its points, or Pass, Fail or Withdrawn. The GPA then uses it instead of the marks so far.",
            )
        };
        let names = ["Code", "Name", "Credits", target, last];
        let widths = [130., 0., 70., 115., 100.];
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
                div().flex().gap(px(8.)).items_end().children(
                    self.edit
                        .iter()
                        .zip(names)
                        .zip(widths)
                        .map(|((input, name), w)| {
                            let f = ui::field(name, Input::new(input), t);
                            if w > 0. {
                                f.w(px(w)).flex_none()
                            } else {
                                f.flex_grow(1.)
                            }
                        }),
                ),
            )
            .child(ui::muted(about, t))
            .children(self.move_row(t, cx))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-c", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save_edit(w, cx))),
                    )
                    .child(
                        ui::ghost("cancel-c", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.discard(w, cx))),
                    )
                    .child(div().flex_grow(1.))
                    .child(self.remove_row(remove_label, t, cx)),
            )
    }
}
