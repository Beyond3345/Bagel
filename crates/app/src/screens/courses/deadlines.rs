//! The deadlines in a learning site's calendar file: which to add, and their weights.

use std::path::Path;

use bagel_core::timetable::{self, Deadline};
use bagel_core::{Error, courses, grades, import};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Div, Entity, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CoursesPage, Form};
use crate::form::{self, Unsaved};
use crate::screens::{count, due_text};
use crate::shell::{Nav, db};
use crate::theme::{BagelTheme, Hue};
use crate::ui;

/// A deadline of the file that is new, or has another time in Bagel.
pub(super) struct Found {
    deadline: Deadline,
    course: String,
    on: bool,
    weight: Entity<InputState>,
}

impl Found {
    pub(super) fn typed(&self, cx: &Context<CoursesPage>) -> String {
        format!("{} {}", self.on, self.weight.read(cx).value())
    }
}

impl CoursesPage {
    /// A file was chosen: lists what Bagel doesn't have. Those still to come are ticked.
    pub(super) fn read_deadlines(
        &mut self,
        file: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let conn = db(cx);
        let read = std::fs::read(file)
            .map_err(Error::from)
            .and_then(|bytes| timetable::deadlines(&conn, bytes));
        let (all, without) = match read {
            Ok(found) => found,
            Err(e) => return self.fail(e, cx),
        };
        let left = match without {
            0 => String::new(),
            n => format!(
                " {} no course in Bagel.",
                if n == 1 {
                    "1 event names".into()
                } else {
                    format!("{n} events name")
                }
            ),
        };
        let total = all.len();
        let news: Vec<Deadline> = (all.into_iter())
            .filter(|d| d.known.is_none() || d.moved())
            .collect();
        if news.is_empty() {
            let said = if total == 0 {
                format!("Nothing to add.{left}")
            } else {
                format!(
                    "Bagel has all {} of that file already.{left}",
                    count(total, "deadline")
                )
            };
            return cx.emit(Nav::Say(said.into()));
        }
        if !self.open_form(Form::Deadlines, [""; 6], window, cx) {
            return;
        }
        let now = chrono::Local::now().naive_local();
        self.dues = (news.into_iter())
            .map(|d| Found {
                course: courses::course(&conn, d.course_id)
                    .map_or_default(|c| c.short().to_owned()),
                on: d.due >= now,
                weight: cx.new(|cx| InputState::new(window, cx).placeholder("0")),
                deadline: d,
            })
            .collect();
        self.unsaved = Unsaved::opened(self.typed(cx));
        if !left.is_empty() {
            cx.emit(Nav::Say(left.trim().to_owned().into()));
        }
    }

    pub(super) fn save_deadlines(&mut self, cx: &mut Context<Self>) {
        let mut chosen = Vec::new();
        for f in self.dues.iter().filter(|f| f.on) {
            let text = f.weight.read(cx).value();
            let weight = if text.trim().is_empty() || f.deadline.known.is_some() {
                Ok(0.0)
            } else {
                grades::parse_weight(&text)
            };
            match weight {
                Ok(w) => chosen.push((f.deadline.clone(), w)),
                Err(e) => {
                    let why = format!("{} {}: {e}", f.course, f.deadline.title);
                    return self.fail(Error::Rule(why), cx);
                }
            }
        }
        if chosen.is_empty() {
            return self.fail(Error::Rule("Tick at least one deadline.".into()), cx);
        }
        let conn = db(cx);
        let add = || {
            let new = timetable::add_deadlines(&conn, &chosen)?;
            (new.into_iter().map(|id| courses::assessment(&conn, id)))
                .collect::<bagel_core::Result<Vec<_>>>()
        };
        let (rows, moved) = match bagel_core::undo::record(&conn, add) {
            Ok(done) => done,
            Err(e) => return self.fail(e, cx),
        };
        let said = match (rows.len(), chosen.len() - rows.len()) {
            (n, 0) => format!("Added {}", count(n, "deadline")),
            (0, n) => format!("Moved {}", count(n, "deadline")),
            (n, m) => format!("Added {}, moved {m}", count(n, "deadline")),
        };
        self.form = Form::None;
        self.dues.clear();
        self.problem = None;
        self.load(cx);
        crate::undo::offer(said, cx, move |conn| {
            if !moved.is_empty() {
                moved.run(conn)?;
            }
            Ok(match import::remove_added(conn, &rows)? {
                0 => None,
                n => Some(format!(
                    "Undone, except {} changed since.",
                    count(n, "assessment")
                )),
            })
        });
        cx.emit(Nav::Changed);
        cx.notify();
    }

    pub(super) fn deadlines_view(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let rows = self.dues.iter().enumerate().map(|(i, f)| {
            let tick = if f.on { "boxc" } else { "box" };
            let colour = if f.on { t.hue(Hue::Emerald).0 } else { t.faint };
            let due = due_text(f.deadline.due);
            let was = f.deadline.known.as_ref().map(|a| {
                let was = a.due_at().map_or("no date".to_owned(), due_text);
                format!("{due}, in Bagel {was}")
            });
            let title = format!("{} · {}", f.course, f.deadline.title);
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(
                    ui::check(div().id(("due", i)), f.on, title.clone(), t)
                        .flex_1()
                        .min_w_0()
                        .min_h(px(32.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(ui::ui_icon(tick, 15., colour))
                        .child(ui::title_detail(title, was.clone().unwrap_or(due), t))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.dues[i].on = !this.dues[i].on;
                            cx.notify();
                        })),
                )
                .when(was.is_none(), |r| {
                    r.child(div().w(px(70.)).flex_none().child(Input::new(&f.weight)))
                        .child(ui::muted("%", t))
                })
        });
        let n = self.dues.iter().filter(|f| f.on).count();
        let keep = |this: &mut Self, _: &mut Window, _: &mut Context<Self>| this.unsaved.keep();
        form::keys(ui::panel(t), Self::save, Self::escape, cx)
            .p(px(12.))
            .gap(px(6.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child("Deadlines in that file"))
            .child(ui::muted(
                "Tick what to add and type what each counts, if you know it. One that is in Bagel at another time moves.",
                t,
            ))
            .children(rows)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::button("save", Some("check"), &format!("Add {n}"), t)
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
