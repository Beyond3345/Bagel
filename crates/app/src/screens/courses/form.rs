//! The new course and new term form, its save logic, and the legacy import.

use bagel_core::courses::{self, CourseInput};
use bagel_core::{Error, import};
use chrono::NaiveDate;
use gpui_kit::component::input::Input;
use gpui_kit::{
    Context, Div, FontWeight, ParentElement as _, PathPromptOptions,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursesPage, Form};
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursesPage {
    pub(super) fn open_form(
        &mut self,
        form: Form,
        placeholders: [&'static str; 4],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form = form;
        self.problem = None;
        for (input, ph) in self.inputs.iter().zip(placeholders) {
            input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder(ph, window, cx);
            });
        }
        cx.notify();
    }

    fn values(&self, cx: &Context<Self>) -> [String; 4] {
        self.inputs
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned())
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let v = self.values(cx);
        let result = match self.form {
            Form::None => return,
            Form::Course(term) => course_input(&v[0], &v[1], &v[2], &v[3])
                .and_then(|input| courses::add_course(&conn, term, &input))
                .map(|_| ()),
            Form::Term => date(&v[2])
                .and_then(|s| Ok((s, date(&v[3])?)))
                .and_then(|(s, e)| courses::add_term(&conn, &v[0], &v[1], s, e))
                .map(|_| ()),
        };
        match result {
            Ok(()) => {
                self.form = Form::None;
                self.problem = None;
                self.load(cx);
                cx.emit(Nav::Changed);
                cx.notify();
            }
            Err(e) => self.fail(e, cx),
        }
    }

    pub(super) fn import(&mut self, cx: &mut Context<Self>) {
        let Some(term) = self.current else {
            return self.fail(
                Error::Rule(
                    "Choose a term first: imported courses go into the current term.".into(),
                ),
                cx,
            );
        };
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dirs))) = paths.await else {
                return;
            };
            let Some(dir) = dirs.into_iter().next() else {
                return;
            };
            this.update(cx, |this, cx| {
                match import::legacy(&db(cx), &dir, term) {
                    Ok(r) => {
                        let text = format!(
                            "Imported {} courses and {} assessments; skipped {}.",
                            r.courses,
                            r.assessments,
                            r.skipped.len()
                        );
                        cx.emit(Nav::Say(text.into()));
                        this.load(cx);
                        cx.emit(Nav::Changed);
                    }
                    Err(e) => this.problem = Some(e.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn form_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let (title, names): (String, [&str; 4]) = match self.form {
            Form::None => return div(),
            Form::Course(term) => {
                let name = self
                    .terms
                    .iter()
                    .find(|(x, _)| x.id == term)
                    .map(|(x, _)| format!("{} · {}", x.year, x.name))
                    .unwrap_or_default();
                (
                    format!("New course in {name}"),
                    ["Code", "Name", "Credits", "Target %"],
                )
            }
            Form::Term => (
                "New term".into(),
                ["Year", "Name", "Starts (YYYY-MM-DD)", "Ends (YYYY-MM-DD)"],
            ),
        };
        let widths = [120., 0., 90., 90.];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_end()
                    .children(self.inputs.iter().zip(names).zip(widths).map(
                        |((input, name), w)| {
                            let f = ui::field(name, Input::new(input), t);
                            if w > 0. {
                                f.w(px(w)).flex_none()
                            } else {
                                f.flex_grow(1.)
                            }
                        },
                    ))
                    .child(
                        ui::button("save", None, "Add", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    )
                    .child(ui::ghost("cancel", None, "Cancel", t).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = Form::None;
                            this.problem = None;
                            cx.notify();
                        },
                    ))),
            )
    }
}

fn date(s: &str) -> bagel_core::Result<Option<NaiveDate>> {
    if s.is_empty() {
        return Ok(None);
    }
    bagel_core::dates::parse_due(s).map(|d| NaiveDate::parse_from_str(&d[..10], "%Y-%m-%d").ok())
}

fn course_input(
    code: &str,
    name: &str,
    credits: &str,
    target: &str,
) -> bagel_core::Result<CourseInput> {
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
                        "The target is a percentage from 0 to 100, or leave it empty.".into(),
                    )
                })?,
        )
    };
    let icon = bagel_core::icons::suggest(name).into_iter().next();
    let hue = icon.as_deref().and_then(bagel_core::icons::hue_of);
    Ok(CourseInput {
        code: code.into(),
        name: name.into(),
        credits,
        target,
        icon,
        hue,
    })
}
