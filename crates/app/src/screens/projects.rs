//! Projects, societies and competitions (owner request, 10 December 2026): work that runs across
//! terms, with deadlines but no weights. Each opens on the course page in its project form.

use bagel_core::courses::{self, Course, PROJECT_KINDS};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};

use super::cv::{Left, guard};
use super::{heading, main_column, short_date};
use crate::form::{self, Unsaved};
use crate::shell::{Nav, Page, Route, db};
use crate::theme::Hue;
use crate::ui::{self, Problem, hue_of};

pub struct ProjectsPage {
    /// Each project with its next pending deadline, if any.
    list: Vec<(Course, Option<courses::Assessment>, usize)>,
    name: Entity<InputState>,
    kind: usize,
    /// The name typed for a new one, not added yet.
    adding: Unsaved,
    problem: Option<Problem>,
    original: bool,
}

impl EventEmitter<Nav> for ProjectsPage {}

impl Page for ProjectsPage {
    fn read_again(&mut self, _: Option<i64>, _: &mut Window, cx: &mut Context<Self>) -> bool {
        self.problem = None;
        self.load(cx);
        cx.notify();
        true
    }
}

impl ProjectsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Name, e.g. Robocon, Cantonese Society")
        });
        guard(cx, Self::leaving);
        let mut me = Self {
            list: Vec::new(),
            name,
            kind: 0,
            adding: Unsaved::opened(vec![String::new()]),
            problem: None,
            original: false,
        };
        me.load(cx);
        me
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let conn = db(cx);
        let r = (|| -> bagel_core::Result<_> {
            courses::projects(&conn)?
                .into_iter()
                .map(|p| {
                    let all = courses::assessments(&conn, p.id)?;
                    let left = all.iter().filter(|a| a.status == "pending").count();
                    let next = all.into_iter().find(|a| a.status == "pending");
                    Ok((p, next, left))
                })
                .collect()
        })();
        match r {
            Ok(list) => self.list = list,
            Err(e) => self.problem = Some(e.into()),
        }
    }

    fn typed(&self, cx: &Context<Self>) -> Vec<String> {
        form::values(std::slice::from_ref(&self.name), cx)
    }

    /// Before another page replaces this one.
    fn leaving(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Left {
        let now = self.typed(cx);
        cx.notify();
        if self.adding.may_close(&now) {
            Left::Unchanged
        } else {
            Left::Stay
        }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving(window, cx);
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.name.update(cx, |s, cx| s.set_value("", window, cx));
        self.adding.keep();
        self.problem = None;
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().to_string();
        match courses::add_project(&db(cx), PROJECT_KINDS[self.kind], &name, None, None) {
            Ok(id) => {
                // it is saved: leaving for its page must not ask about it
                self.clear(window, cx);
                cx.emit(Nav::Changed);
                cx.emit(Nav::Go(Route::Course(id)));
            }
            Err(e) => {
                self.problem = Some(e.into());
                cx.notify();
            }
        }
    }
}

impl Render for ProjectsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.name.read(cx).value().is_empty() {
            crate::shell::busy(cx);
        }
        let t = ui::theme(cx);
        let me = cx.entity();
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.adding.keep();
        let add = form::keys(ui::panel(&t), Self::add, Self::escape, cx)
            .p(px(10.))
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_grow(1.).min_w(px(200.)).child(Input::new(&self.name)))
                    .child(ui::seg(
                        "new-kind",
                        &["Project", "Society", "Competition"],
                        self.kind,
                        &t,
                        move |i, _, cx| {
                            me.update(cx, |this, cx| {
                                this.kind = i;
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        ui::button("add-project", Some("plus"), "Add", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.add(w, cx))),
                    ),
            )
            .children(self.adding.question(&t, Self::clear, keep, cx))
            .child(ui::muted(
                "For what runs across terms: societies, projects, competitions. They get deadlines without weights, linked files and Library material, and their deadlines show on Today.",
                &t,
            ));
        let mut panel = ui::panel(&t);
        let n = self.list.len();
        if n == 0 {
            panel = panel.child(ui::row(&t, true).child(ui::muted("No projects yet.", &t)));
        }
        let now = chrono::Local::now().naive_local();
        for (i, (p, next, left)) in self.list.iter().enumerate() {
            let next = next.as_ref().filter(|_| !p.archived);
            let late = next
                .and_then(courses::Assessment::due_at)
                .is_some_and(|d| d < now);
            let id = p.id;
            let (k, _) = t.hue(hue_of(p.hue.as_deref()));
            let when = when_text(p, next, late);
            panel = panel.child(
                div()
                    .id(("project", u64::try_from(id).unwrap_or_default()))
                    .map(|d| ui::press(d, p.name.clone(), &t))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.subtle))
                    .child(
                        ui::row(&t, i + 1 == n)
                            .child(ui::icon(
                                crate::assets::course_icon(p.icon_or_default()),
                                16.,
                                k,
                            ))
                            .child(
                                div()
                                    .flex_grow(1.)
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(p.name.clone()),
                                    )
                                    .child(
                                        ui::muted(when, &t)
                                            .when(late, |w| w.text_color(t.hue(Hue::Red).0)),
                                    ),
                            )
                            .child(ui::tag(ui::project_word(&p.kind), None, &t))
                            .child(
                                div()
                                    .w(px(90.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .child(ui::muted(format!("{left} to go"), &t)),
                            ),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Course(id))))),
            );
        }
        let toggle = {
            let me = cx.entity();
            move |_: &mut Window, cx: &mut gpui_kit::App| {
                me.update(cx, |this, cx| {
                    this.original = !this.original;
                    cx.notify();
                });
            }
        };
        main_column()
            .id("projects")
            .overflow_y_scrollbar()
            .child(heading("Projects", "", &t))
            .child(add)
            .when_some(self.problem.as_ref(), |m, p| {
                m.child(ui::error_box("projects-err", p, self.original, &t, toggle))
            })
            .child(panel)
    }
}

/// "Next: Round 1 · Fri 8 Jan", "Was due: …" for a late one, or why there is none.
fn when_text(p: &Course, next: Option<&courses::Assessment>, late: bool) -> String {
    match next {
        Some(a) => {
            let day = a
                .due_at()
                .map_or_else(|| a.due.clone(), |d| short_date(d.date()));
            let word = if late { "Was due" } else { "Next" };
            format!("{word}: {} · {day}", a.title)
        }
        None if p.archived => "Archived: off the sidebar and Today".into(),
        None => "No deadlines to go".into(),
    }
}
