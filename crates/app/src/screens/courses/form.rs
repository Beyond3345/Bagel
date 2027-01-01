//! The course and term forms, their save logic, and the legacy and timetable imports.

use bagel_core::courses::{self, CourseInput};
use bagel_core::files::{self, Folder};
use bagel_core::{Error, grades, import, study};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursesPage, Form};
use crate::form::{self, Unsaved};
use crate::screens::count;
use crate::screens::cv::Left;
use crate::screens::{term_input, term_texts};
use crate::shell::{Nav, Route, Start, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursesPage {
    pub(super) fn on_wam(cx: &Context<Self>) -> bool {
        study::scale(&db(cx)).ok().flatten() == Some(grades::Scale::Wam)
    }

    pub(super) fn add_course(&mut self, term: i64, window: &mut Window, cx: &mut Context<Self>) {
        let target = if Self::on_wam(cx) { "80" } else { "80 or 4.0" };
        let ph = ["CIVL2101", "Structural Analysis", "3", target, "", ""];
        self.open_form(Form::Course(term), ph, window, cx);
    }

    pub(super) fn open_form(
        &mut self,
        form: Form,
        placeholders: [&'static str; 6],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.close(cx) {
            return false;
        }
        self.form = form;
        self.folder = None;
        self.added = None;
        // it opens under the header, perhaps far above the term it was opened from
        self.scroll.scroll_to_item(0);
        for (input, ph) in self.inputs.iter().zip(placeholders) {
            input.update(cx, |s, cx| {
                s.set_value("", window, cx);
                s.set_placeholder(ph, window, cx);
            });
        }
        self.unsaved = Unsaved::opened(self.typed(cx));
        self.inputs[0].update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
        true
    }

    /// What the open form holds.
    pub(super) fn typed(&self, cx: &Context<Self>) -> Vec<String> {
        if matches!(self.form, Form::Grades(_)) {
            let fields: Vec<_> = self.finals.iter().map(|(_, i)| i.clone()).collect();
            return form::values(&fields, cx);
        }
        if self.form == Form::Deadlines {
            return self.dues.iter().map(|d| d.typed(cx)).collect();
        }
        let fields: Vec<_> = self.inputs.iter().chain(&self.folder).cloned().collect();
        form::values(&fields, cx)
    }

    /// Closes the form, or asks when something in it isn't saved. `false` means it asks.
    fn close(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.typed(cx);
        let closes = self.form == Form::None || self.unsaved.may_close(&now);
        if closes {
            self.form = Form::None;
            self.problem = None;
        } else {
            self.scroll.scroll_to_item(0);
        }
        cx.notify();
        closes
    }

    pub(super) fn discard(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.form = Form::None;
        self.problem = None;
        cx.notify();
    }

    pub(super) fn escape(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.close(cx);
    }

    /// Before another page replaces this one.
    pub(super) fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        if self.close(cx) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    /// The course form for the current term ("Add course" in the palette).
    pub fn new_course(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(term) = self.current else { return };
        self.add_course(term, window, cx);
    }

    /// The term form, filled with the term's current values.
    pub(super) fn edit_term(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((term, _)) = self.terms.iter().find(|(t, _)| t.id == id) else {
            return;
        };
        let values = term_texts(term);
        let ph = [
            "Year",
            "Name",
            "YYYY-MM-DD",
            "YYYY-MM-DD",
            "optional",
            "optional",
        ];
        if !self.open_form(Form::EditTerm(id), ph, window, cx) {
            return;
        }
        for (input, v) in self.inputs.iter().zip(values) {
            input.update(cx, |s, cx| s.set_value(v, window, cx));
        }
        self.folder = folder_of(&db(cx), id)
            .map(|name| cx.new(|cx| InputState::new(window, cx).default_value(name)));
        self.unsaved = Unsaved::opened(self.typed(cx));
    }

    fn values(&self, cx: &Context<Self>) -> [String; 6] {
        self.inputs
            .clone()
            .map(|i| i.read(cx).value().trim().to_owned())
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let conn = db(cx);
        let v = self.values(cx);
        let result = match self.form {
            Form::None => return,
            Form::Grades(_) => return self.save_grades(cx),
            Form::Deadlines => return self.save_deadlines(cx),
            Form::Course(term) => {
                let bands = study::bands(&conn).unwrap_or_default();
                course_input(&v[0], &v[1], &v[2], &v[3], &bands)
                    .and_then(|input| courses::add_course(&conn, term, &input))
                    .and_then(|id| {
                        courses::colour_new(&conn, id).map(|()| Some(Folder::Course(id)))
                    })
            }
            Form::Term => term_input(&v[0], &v[1..]).and_then(|t| {
                let tx = conn.unchecked_transaction()?;
                let id = courses::add_term(&tx, &t.year, &t.name, t.starts, t.ends)?;
                courses::update_term(&tx, id, &t)?;
                tx.commit()?;
                Ok(Some(Folder::Term(id)))
            }),
            Form::EditTerm(id) => self.save_term(id, cx).map(|()| None),
        };
        let new = match result {
            Ok(new) => new,
            Err(e) => return self.fail(e, cx),
        };
        let what = if matches!(self.form, Form::Course(_)) {
            "course"
        } else {
            "term"
        };
        self.problem = None;
        if let (Form::Course(_), Some(Folder::Course(id))) = (self.form, new) {
            // it stays open for the next course
            let code = courses::normalise_code(&v[0]);
            cx.emit(Nav::Say(format!("{code} added").into()));
            self.added = Some((id, code));
            for input in &self.inputs {
                input.update(cx, |s, cx| s.set_value("", window, cx));
            }
            self.unsaved = Unsaved::opened(self.typed(cx));
            self.inputs[0].update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.form = Form::None;
        }
        self.load(cx);
        // The organised folder gets the new term's or course's folders (no-op when not
        // organising). It is saved by now, so a failure is told without keeping the form open:
        // adding again would only say it already exists.
        if let Some(Err(e)) = new.map(|n| files::ensure(&conn, n)) {
            let problem = ui::Problem {
                plain: format!(
                    "The {what} is saved, but its folder couldn't be made. Check that your University folder is there and can be written to. {e}"
                )
                .into(),
                original: e.original().into(),
            };
            self.fail(problem, cx);
        }
        cx.emit(Nav::Changed);
        cx.notify();
    }

    /// Saves the edited term; its folder first, since a name that is taken saves nothing.
    fn save_term(&self, id: i64, cx: &mut Context<Self>) -> bagel_core::Result<()> {
        let conn = db(cx);
        let terms = courses::terms(&conn)?;
        let term = (terms.iter().find(|t| t.id == id))
            .ok_or_else(|| Error::Rule("That term no longer exists.".into()))?;
        let folder = folder_of(&conn, id);
        let mut fresh = term_texts(term).to_vec();
        fresh.extend(folder.clone());
        let v = self.unsaved.over(&self.typed(cx), fresh);
        let input = term_input(&v[0], &v[1..6])?;
        if let Some(name) = v.get(6).filter(|n| folder.as_ref() != Some(*n)) {
            if name.trim().is_empty() {
                return Err(Error::Rule("Type a name for the term's folder.".into()));
            }
            let name = files::rename_folder(&conn, Folder::Term(id), name)?;
            cx.emit(Nav::Say(format!("The term's folder is now {name}.").into()));
        }
        courses::update_term(&conn, id, &input)
    }

    pub(super) fn import(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(term) = self.current else {
            return self.fail(
                Error::Rule(
                    "Choose a term first: imported courses go into the current term.".into(),
                ),
                cx,
            );
        };
        crate::pick::here(false, "Import", window, cx, move |this, dir, _, cx| {
            match import::legacy(&db(cx), &dir, term) {
                Ok(r) => {
                    this.problem = None;
                    let text = format!(
                        "Imported {} and {}.",
                        count(r.courses, "course"),
                        count(r.assessments, "assessment"),
                    );
                    cx.emit(Nav::Say(text.clone().into()));
                    this.load(cx);
                    // on the page: each line is something to put right by hand
                    if !r.skipped.is_empty() {
                        let e =
                            Error::Rule(format!("{text} Check these:\n{}", r.skipped.join("\n")));
                        this.fail(e, cx);
                    }
                    cx.emit(Nav::Changed);
                }
                Err(e) => this.fail(e, cx),
            }
            cx.notify();
        });
    }

    /// Reads the class timetable from an .ics file.
    pub fn import_timetable(window: &Window, cx: &mut Context<Self>) {
        crate::pick::here(true, "Import", window, cx, |this, file, _, cx| {
            this.timetable_chosen(file, cx);
        });
    }

    /// Under a term's form: Remove for an empty term, else what to do first.
    fn remove_term_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let Form::EditTerm(id) = self.form else {
            return None;
        };
        let (_, list) = self.terms.iter().find(|(x, _)| x.id == id)?;
        Some(if list.is_empty() {
            div()
                .flex()
                .child(
                    ui::ghost("remove-term", None, "Remove term", t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let gone = |c: &_| files::remove_term(c, id);
                            match crate::undo::record("Term removed", cx, gone) {
                                Ok(()) => {
                                    this.form = Form::None;
                                    this.problem = None;
                                    this.load(cx);
                                    cx.emit(Nav::Changed);
                                    cx.notify();
                                }
                                Err(e) => this.fail(e, cx),
                            }
                        },
                    )),
                )
        } else {
            ui::muted(
                "To remove this term, first move its courses to another one (open a course, then Edit) or remove them.",
                t,
            )
        })
    }

    /// For "Term 1 (2)", as sync names a term that was added on two computers. It can move the
    /// courses' folders, which Undo doesn't move back: asked first.
    fn merge_term_row(
        &self,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let Form::EditTerm(id) = self.form else {
            return None;
        };
        let (into, name) = files::twin(&db(cx), Folder::Term(id)).ok()??;
        let question = format!(
            "Its courses go to {name}, their folders too, and this one is removed. This can't be undone."
        );
        let yes = cx.listener(move |this, _: &gpui_kit::ClickEvent, _, cx| {
            match bagel_core::files::merge_term(&db(cx), id, into) {
                Ok(note) => {
                    this.form = Form::None;
                    this.problem = None;
                    this.load(cx);
                    cx.emit(Nav::Changed);
                    let said = note.unwrap_or_else(|| "The terms are merged.".into());
                    cx.emit(Nav::Say(said.into()));
                    cx.notify();
                }
                Err(e) => this.fail(e, cx),
            }
        });
        let label = format!("Merge into {name}");
        Some(crate::screens::cv::ask_first(
            "merge-term",
            &label,
            question,
            "Merge",
            t,
            window,
            cx,
            yes,
        ))
    }

    pub(super) fn form_view(
        &self,
        t: &BagelTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = if Self::on_wam(cx) {
            "Target %"
        } else {
            "Target (% / GPA)"
        };
        let course_names = ["Code", "Name", "Credits", target];
        let (title, names): (String, &[&str]) = match self.form {
            Form::None => return div(),
            Form::Grades(term) => return self.grades_view(term, t, cx),
            Form::Deadlines => return self.deadlines_view(t, cx),
            Form::Course(term) => {
                let name = self
                    .terms
                    .iter()
                    .find(|(x, _)| x.id == term)
                    .map_or_default(|(x, _)| format!("{} · {}", x.year, x.name));
                (format!("New course in {name}"), &course_names)
            }
            Form::Term | Form::EditTerm(_) => (
                if self.form == Form::Term {
                    "New term"
                } else {
                    "Edit term"
                }
                .into(),
                &["Year", "Name", "Starts", "Ends", "Exams from", "Exams to"],
            ),
        };
        let widths = match self.form {
            Form::Course(_) => [130., 0., 90., 120., 0., 0.],
            _ => [100., 0., 110., 110., 110., 110.],
        };
        form::keys(ui::panel(t), Self::save, Self::escape, cx)
            .p(px(12.))
            .gap(px(10.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .flex_wrap()
                    .items_end()
                    .children(self.inputs.iter().zip(names).zip(widths).map(
                        |((input, name), w)| {
                            let f = ui::field(name, Input::new(input), t);
                            if w > 0. {
                                f.w(px(w)).flex_none()
                            } else {
                                f.flex_grow(1.).min_w(px(160.))
                            }
                        },
                    ))
                    .child(
                        ui::button(
                            "save",
                            None,
                            if matches!(self.form, Form::EditTerm(_)) {
                                "Save"
                            } else {
                                "Add"
                            },
                            t,
                        )
                        .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                    )
                    .child(if self.added.is_some() {
                        // what is typed by now isn't added yet, so it asks
                        ui::ghost("done", None, "Done", t)
                            .on_click(cx.listener(|this, _, w, cx| this.escape(w, cx)))
                    } else {
                        ui::ghost("cancel", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.discard(w, cx)))
                    }),
            )
            .children(self.folder.as_ref().map(|name| {
                ui::field("Folder in your University folder", Input::new(name), t)
                    .max_w(px(320.))
                    .debug_selector(|| "term-folder".into())
            }))
            .children(self.added.as_ref().map(|(id, code)| {
                let to = Route::Course(*id);
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(ui::muted(format!("{code} added. Type the next one, or"), t))
                    .child(
                        ui::ghost("paste-into", Some("clip"), "Paste its assessments", t).on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(Nav::Start(to, Start::PasteTable));
                            }),
                        ),
                    )
            }))
            .children(
                self.unsaved
                    .question(t, Some(Self::save), Self::discard, cx),
            )
            .children(self.merge_term_row(t, window, cx))
            .children(self.remove_term_row(t, cx))
    }
}

/// The term's folder, when it can be renamed: Bagel organises the University folder, and no other
/// term has this one too.
fn folder_of(conn: &bagel_core::rusqlite::Connection, id: i64) -> Option<String> {
    files::root(conn).ok().flatten()?;
    let name = files::term_folder(conn, id).ok()?;
    (!files::folder_shared(conn, Folder::Term(id)).unwrap_or(true)).then_some(name)
}

fn course_input(
    code: &str,
    name: &str,
    credits: &str,
    target: &str,
    bands: &[grades::Band],
) -> bagel_core::Result<CourseInput> {
    let credits = grades::parse_credits(credits)?;
    let target = grades::parse_target(target, bands)?;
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
