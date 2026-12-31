//! Importing the timetable, and the question first when there is one: a second file may be a
//! newer timetable, or the labs beside the lectures.

use std::path::{Path, PathBuf};

use bagel_core::{Error, timetable};
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::CoursesPage;
use crate::screens::count;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursesPage {
    /// A file was chosen: read at once into an empty timetable, asked about otherwise.
    pub(super) fn timetable_chosen(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if timetable::count(&db(cx)).unwrap_or(0) == 0 {
            return self.read_timetable(&file, false, cx);
        }
        self.problem = None;
        self.timetable = Some(file);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn read_timetable(&mut self, file: &Path, add: bool, cx: &mut Context<Self>) {
        self.timetable = None;
        let today = chrono::Local::now().date_naive();
        let had = timetable::count(&db(cx)).unwrap_or(0);
        let r = std::fs::read(file)
            .map_err(Error::from)
            .and_then(|bytes| timetable::import_as(&db(cx), bytes, today, add));
        match r {
            Ok(done) => {
                let (n, skipped) = (done.classes, done.skipped);
                let classes = |n: usize| format!("{n} class{}", if n == 1 { "" } else { "es" });
                let did = match (add, had) {
                    (true, _) if n == 0 => "Nothing new in that file".to_owned(),
                    (true, _) => format!("Added {}", classes(n)),
                    (false, 0) => format!("Imported {}", classes(n)),
                    (false, _) => format!("Replaced the timetable: {} now", classes(n)),
                };
                let more = if skipped > 0 {
                    format!("; left out {}", count(skipped, "other event"))
                } else {
                    String::new()
                };
                let no_course = match done.without_course {
                    _ if n == 0 => String::new(),
                    0 => String::new(),
                    none if none >= n => " None of them names a course in Bagel.".into(),
                    1 => " 1 of them names no course in Bagel.".into(),
                    some => format!(" {some} of them name no course in Bagel."),
                };
                cx.emit(Nav::Say(format!("{did}{more}.{no_course}").into()));
                cx.emit(Nav::Changed);
            }
            Err(e) => self.fail(e, cx),
        }
        cx.notify();
    }

    /// Under the heading, once a second file is chosen.
    pub(super) fn timetable_question(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let file = self.timetable.clone()?;
        let n = timetable::count(&db(cx)).unwrap_or(0);
        let name = file
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let them = if n == 1 {
            "the class".to_owned()
        } else {
            format!("the {n} classes")
        };
        let read = |id: &'static str, label: &str, add: bool| {
            let file = file.clone();
            ui::button(id, None, label, t)
                .on_click(cx.listener(move |this, _, _, cx| this.read_timetable(&file, add, cx)))
        };
        Some(
            ui::panel(t).w_full().p(px(12.)).gap(px(8.)).child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w(px(240.)).child(ui::muted(
                        format!("Replace {them} in Bagel with {name}, or add to them?"),
                        t,
                    )))
                    .child(read("timetable-replace", "Replace", false))
                    .child(read("timetable-add", "Add to them", true))
                    .child(
                        ui::ghost("timetable-cancel", None, "Cancel", t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.timetable = None;
                                cx.notify();
                            },
                        )),
                    ),
            ),
        )
    }
}
