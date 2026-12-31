//! The final grades of an ended term, entered in one form.

use bagel_core::courses::{self, Course, Term};
use bagel_core::{grades, study};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AppContext as _, Context, Div, FontWeight, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursesPage, Form};
use crate::form::{self, Unsaved};
use crate::screens::percent;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CoursesPage {
    /// Opens the form for a term's courses without a final grade.
    pub fn enter_grades(&mut self, term: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((of, list)) = self.terms.iter().find(|(t, _)| t.id == term) else {
            return;
        };
        let today = chrono::Local::now().date_naive();
        let open: Vec<Course> = (courses::without_grade(of, list, today).into_iter())
            .cloned()
            .collect();
        if open.is_empty() || !self.open_form(Form::Grades(term), [""; 6], window, cx) {
            return;
        }
        let word = if Self::on_wam(cx) {
            "e.g. 78"
        } else {
            "e.g. B+"
        };
        self.finals = (open.into_iter())
            .map(|c| {
                (
                    c,
                    cx.new(|cx| InputState::new(window, cx).placeholder(word)),
                )
            })
            .collect();
        self.unsaved = Unsaved::opened(self.typed(cx));
        self.finals[0].1.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Saves the grades filled in; the others stay for later.
    pub(super) fn save_grades(&mut self, cx: &mut Context<Self>) {
        let typed = |(c, input): &(Course, gpui_kit::Entity<InputState>)| {
            let grade = input.read(cx).value().trim().to_owned();
            (!grade.is_empty()).then(|| (c.clone(), grade))
        };
        let filled: Vec<_> = self.finals.iter().filter_map(typed).collect();
        if filled.is_empty() {
            let why = "Enter at least one final grade.".into();
            return self.fail(bagel_core::Error::Rule(why), cx);
        }
        let grades: Vec<_> = filled.iter().map(|(c, g)| (c, g.clone())).collect();
        let save = |conn: &_| courses::set_final_grades(conn, &grades);
        if let Err(e) = crate::undo::record("Final grades entered", cx, save) {
            return self.fail(e, cx);
        }
        self.form = Form::None;
        self.problem = None;
        self.load(cx);
        cx.emit(Nav::Changed);
        cx.notify();
    }

    /// "Enter final grades · 5" beside an ended term.
    pub(super) fn grades_button(
        term: &Term,
        list: &[Course],
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let today = chrono::Local::now().date_naive();
        let (id, n) = (term.id, courses::without_grade(term, list, today).len());
        let key = ("grades-in", u64::try_from(id).unwrap_or_default());
        (n > 0).then(|| {
            ui::ghost(key, Some("check"), "Enter final grades", t)
                .on_click(cx.listener(move |this, _, w, cx| this.enter_grades(id, w, cx)))
        })
    }

    pub(super) fn grades_view(&self, term: i64, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let name = (self.terms.iter().find(|(x, _)| x.id == term))
            .map_or_default(|(x, _)| format!("{} · {}", x.year, x.name));
        let about = match study::scale(&db(cx)).ok().flatten() {
            Some(grades::Scale::Wam) => "A mark such as 78, or Pass, Fail or Withdrawn.",
            _ => "A letter such as B+, its points, or Pass, Fail or Withdrawn.",
        };
        let rows = self.finals.iter().map(|(c, input)| {
            let so_far = (self.so_far.get(&c.id).copied().flatten())
                .map_or("no marks".to_owned(), |p| format!("{} so far", percent(p)));
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(104.))
                        .flex_none()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(c.code.clone()),
                )
                .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                .child(ui::muted(so_far, t).flex_none())
                .child(div().w(px(110.)).flex_none().child(Input::new(input)))
        });
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.unsaved.keep();
        form::keys(ui::panel(t), Self::save, Self::escape, cx)
            .p(px(12.))
            .gap(px(8.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Final grades for {name}")),
            )
            .child(ui::muted(
                format!("{about} Leave out what isn't out yet."),
                t,
            ))
            .children(rows)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save", Some("check"), "Save", t)
                            .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                    )
                    .child(
                        ui::ghost("cancel", None, "Cancel", t)
                            .on_click(cx.listener(|this, _, w, cx| this.discard(w, cx))),
                    ),
            )
            .children(self.unsaved.question(t, Self::discard, keep, cx))
    }
}
