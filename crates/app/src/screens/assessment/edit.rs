//! The edit panel for an assessment and its save logic.

use bagel_core::Error;
use bagel_core::courses::{self, AssessmentInput};
use bagel_core::cv;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, Entity, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::{AssessmentPage, trim};
use crate::shell::{CvAt, Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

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
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }

    pub(super) fn open_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(a) = self.a.clone() else { return };
        if self.edit.take().is_some() {
            return cx.notify();
        }
        let values = [
            a.title,
            a.weight.to_string(),
            a.due.replace('T', " "),
            trim(a.max_score),
        ];
        self.edit = Some(values.map(|v| cx.new(|cx| InputState::new(window, cx).default_value(v))));
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let (Some(a), Some(edit)) = (self.a.clone(), self.edit.clone()) else {
            return;
        };
        let [title, weight, due, max] = edit.map(|i| i.read(cx).value().trim().to_owned());
        let r = (|| -> bagel_core::Result<()> {
            let weight = weight.trim_end_matches('%').parse::<u32>().map_err(|_| {
                Error::Rule("Enter the weight as a whole percentage, for example 15.".into())
            })?;
            let max = max
                .parse::<f64>()
                .ok()
                .filter(|m| *m > 0.0)
                .ok_or_else(|| {
                    Error::Rule(
                        "The maximum score must be a number above 0, for example 100.".into(),
                    )
                })?;
            courses::update_assessment(
                &db(cx),
                a.id,
                &AssessmentInput {
                    kind: a.kind.clone(),
                    title,
                    weight,
                    due,
                    max_score: Some(max),
                },
            )
        })();
        if r.is_ok() {
            self.edit = None;
        }
        self.done(r, cx);
    }

    pub(super) fn edit_panel(
        edit: &[Entity<InputState>; 4],
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let names = ["Title", "Weight %", "Due (YYYY-MM-DD HH:MM)", "Out of"];
        let widths = [0., 80., 170., 70.];
        ui::panel(t)
            .p(px(12.))
            .gap(px(10.))
            .child(div().flex().gap(px(8.)).items_end().children(
                edit.iter().zip(names).zip(widths).map(|((i, n), w)| {
                    let f = ui::field(n, Input::new(i), t);
                    if w > 0. {
                        f.w(px(w)).flex_none()
                    } else {
                        f.flex_grow(1.)
                    }
                }),
            ))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save-a", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                    )
                    .child(
                        ui::ghost("cancel-a", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.edit = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(div().flex_grow(1.))
                    .child(
                        ui::ghost("remove-a", None, "Remove assessment", t)
                            .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
                    ),
            )
    }
}
