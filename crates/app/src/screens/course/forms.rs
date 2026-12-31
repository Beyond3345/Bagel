//! The edit panel with its save logic, and removing the course.

use bagel_core::courses::{self, Course, CourseInput, PROJECT_KINDS};
use bagel_core::grades;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursePage, Panel};
use crate::screens::add_row::Added;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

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
        self.add.update(cx, |row, cx| row.focus(window, cx));
        // the add row is under the table: focusing it doesn't scroll there
        self.scroll.scroll_to_bottom();
    }

    pub(super) fn on_added(&mut self, added: &Added, cx: &mut Context<Self>) {
        match added {
            Added::Yes(id) => {
                self.pulse = Some(*id);
                self.done(Ok(()), cx);
            }
            Added::No => self.scroll.scroll_to_bottom(),
            Added::Escape => {}
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let open = self.panel == Panel::Edit;
        if !self.close(cx) || open {
            return;
        }
        self.confirm_remove = None;
        self.placing = None;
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
            .children(self.place_row(t, cx))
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
