//! The add row, the edit panel and the pasted-table import, with their save logic.

use bagel_core::courses::{self, AssessmentInput, CourseInput, KINDS};
use bagel_core::{Error, import};
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursePage, Panel};
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursePage {
    pub(super) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let [title, weight, due] = self
            .add
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned());
        let kind = self
            .kind
            .map_or_else(|| import::kind_from_title(&title), |k| KINDS[k]);
        let r = weight
            .trim_end_matches('%')
            .parse::<u32>()
            .map_err(|_| Error::Rule("Enter the weight as a whole percentage, for example 15. Use 0 for work that does not count.".into()))
            .and_then(|weight| {
                let input = AssessmentInput { kind: kind.into(), title, weight, due, max_score: None };
                courses::add_assessment(&db(cx), self.id(), &input).map(|_| ())
            });
        let ok = r.is_ok();
        self.done(r, cx);
        if ok {
            self.kind = None;
            for i in &self.add {
                i.update(cx, |s, cx| s.set_value("", window, cx));
            }
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.course.clone() else { return };
        let values = [
            c.code,
            c.name,
            c.credits.to_string(),
            c.target.map(|t| t.to_string()).unwrap_or_default(),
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
        let r = (|| -> bagel_core::Result<()> {
            let credits = credits
                .parse::<u32>()
                .ok()
                .filter(|c| *c > 0)
                .ok_or_else(|| {
                    Error::Rule("Credits must be a whole number above 0, for example 3.".into())
                })?;
            let target = if target.is_empty() {
                None
            } else {
                Some(
                    target
                        .trim_end_matches('%')
                        .parse::<u32>()
                        .ok()
                        .filter(|t| *t <= 100)
                        .ok_or_else(|| {
                            Error::Rule(
                                "The target is a percentage from 0 to 100, or leave it empty."
                                    .into(),
                            )
                        })?,
                )
            };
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
        ui::panel(t)
            .p(px(10.))
            .gap(px(8.))
            .child(ui::seg("kind", &words, selected, t, move |i, _, cx| {
                me.update(cx, |this, cx| {
                    this.kind = Some(i);
                    cx.notify();
                });
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).child(Input::new(&self.add[0])))
                    .child(div().w(px(80.)).child(Input::new(&self.add[1])))
                    .child(div().w(px(150.)).child(Input::new(&self.add[2])))
                    .child(
                        ui::button("add-a", Some("plus"), "Add", t)
                            .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
                    ),
            )
    }

    pub(super) fn edit_panel(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let names = ["Code", "Name", "Credits", "Target %", "Final grade"];
        let widths = [110., 0., 70., 80., 90.];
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
                    .child(ui::ghost("remove-c", None, remove_label, t).on_click(cx.listener(|this, _, _, cx| this.remove(cx)))),
            )
    }
}
