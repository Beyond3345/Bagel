//! The rarer actions of the Courses page, behind "More".

use bagel_core::{Error, study, timetable};
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::CoursesPage;
use crate::screens::count;
use crate::shell::{Nav, Route, Start, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursesPage {
    /// A line of its own under the heading.
    pub(super) fn more_row(t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        type Act = fn(&mut CoursesPage, &mut Window, &mut Context<CoursesPage>);
        let actions: [(&'static str, &str, &str, Act); 6] = [
            ("timetable", "cal", "Import timetable", |_, w, cx| {
                Self::import_timetable(w, cx);
            }),
            (
                "dues-in",
                "cal",
                "Add deadlines from a calendar file",
                |_, w, cx| {
                    crate::pick::here(true, "Read", w, cx, |this, file, w, cx| {
                        this.read_deadlines(&file, w, cx);
                    });
                },
            ),
            (
                "dues-out",
                "ext",
                "Export deadlines",
                Self::export_deadlines,
            ),
            ("sheet", "ext", "Save as a spreadsheet", Self::save_sheet),
            ("new-year", "plus", "Start a new year", |_, _, cx| {
                cx.emit(Nav::Start(Route::Setup, Start::NewYear));
            }),
            (
                "import",
                "folder",
                "Import from the old app",
                |this, w, cx| {
                    this.import(w, cx);
                },
            ),
        ];
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(actions.map(|(id, glyph, label, act)| {
                ui::ghost(id, Some(glyph), label, t)
                    .on_click(cx.listener(move |this, _, w, cx| act(this, w, cx)))
            }))
    }

    /// The term's deadlines as a file for a phone's calendar.
    fn export_deadlines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = chrono::Local::now().naive_local();
        let r = (self.current)
            .ok_or_else(|| Error::Rule("Add a term first.".into()))
            .and_then(|term| timetable::export(&db(cx), term, now));
        let (text, n) = match r {
            Ok((_, 0)) => {
                let none = "This term has no deadline to come.".into();
                return self.fail(Error::Rule(none), cx);
            }
            Ok(found) => found,
            Err(e) => return self.fail(e, cx),
        };
        let said = format!(
            "Saved {}. Open the file to add them to your calendar; one saved later updates the same events.",
            count(n, "deadline")
        );
        self.save_as("Bagel deadlines.ics", text, said, window, cx);
    }

    fn save_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match study::spreadsheet(&db(cx)) {
            Ok(text) => {
                let said = "Saved your courses as a spreadsheet.".into();
                self.save_as("Courses.csv", text, said, window, cx);
            }
            Err(e) => self.fail(e, cx),
        }
    }

    fn save_as(
        &mut self,
        name: &str,
        text: String,
        said: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.problem = None;
        crate::pick::save(
            name,
            window,
            cx,
            move |this, path, _, cx| match std::fs::write(&path, text) {
                Ok(()) => cx.emit(Nav::Say(said.into())),
                Err(e) => this.fail(Error::from(e), cx),
            },
        );
        cx.notify();
    }
}
