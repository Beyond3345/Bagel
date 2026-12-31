//! Where a course or project is kept: another term, or the archive.

use bagel_core::courses::{self, Course};
use bagel_core::files;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::CoursePage;
use crate::screens::final_words;
use crate::shell::{Nav, Route, db};
use crate::theme::BagelTheme;
use crate::ui;

/// What the terms shown in the edit panel are for.
#[derive(Clone, Copy)]
pub(super) enum Place {
    Move,
    Again,
}

impl CoursePage {
    fn move_to(&mut self, term: i64, name: &str, cx: &mut Context<Self>) {
        // it closes the panel, so what is typed there is asked about first
        if !self.close(cx) {
            return;
        }
        let conn = db(cx);
        let (id, before) = (self.id(), self.course.as_ref().and_then(|c| c.term_id));
        let r = files::move_course(&conn, id, term).map(|note| {
            if let Some(before) = before {
                crate::undo::offer("Course moved", cx, move |c| {
                    files::move_course(c, id, before)
                });
            }
            // the move is saved; a folder that can't be made now is made when next needed
            let _ = files::ensure_course(&conn, self.id());
            let note = note.map_or(String::new(), |n| format!(" {n}"));
            cx.emit(Nav::Say(format!("Moved to {name}.{note}").into()));
        });
        self.done(r, cx);
    }

    /// The same course in another term: this one is failed, or its grade isn't enough.
    fn take_again(&mut self, term: i64, name: &str, cx: &mut Context<Self>) {
        if !self.close(cx) {
            return;
        }
        let conn = db(cx);
        match courses::take_again(&conn, self.id(), term) {
            Ok(new) => {
                // the course is saved; a folder that can't be made now is made when next needed
                let _ = files::ensure_course(&conn, new);
                cx.emit(Nav::Changed);
                let text = format!("Added to {name}, with its sources from the Library.");
                cx.emit(Nav::GoSay(Route::Course(new), text.into()));
            }
            Err(e) => self.fail(e, cx),
        }
    }

    /// "Move to another term" and, with a final grade, "Take it again"; then the terms to
    /// choose from.
    pub(super) fn place_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let c = self.course.as_ref()?;
        let terms: Vec<_> = courses::terms(&db(cx))
            .unwrap_or_default()
            .into_iter()
            .filter(|x| Some(x.id) != c.term_id)
            .collect();
        if terms.is_empty() {
            return None;
        }
        let row = div().flex().flex_wrap().items_center().gap(px(8.));
        let Some(place) = self.placing else {
            let button = |key, word, place| {
                ui::ghost(key, None, word, t).on_click(cx.listener(move |this, _, _, cx| {
                    this.placing = Some(place);
                    cx.notify();
                }))
            };
            return Some(
                row.child(button("move-c", "Move to another term", Place::Move))
                    .children(
                        (c.grade.is_some())
                            .then(|| button("again-c", "Take it again", Place::Again)),
                    ),
            );
        };
        let to = terms.into_iter().rev().map(|x| {
            let name = format!("{} · {}", x.year, x.name);
            let key = ("move-to", u64::try_from(x.id).unwrap_or_default());
            ui::ghost(key, None, &name, t).on_click(cx.listener(
                move |this, _, _, cx| match place {
                    Place::Move => this.move_to(x.id, &name, cx),
                    Place::Again => this.take_again(x.id, &name, cx),
                },
            ))
        });
        let word = match place {
            Place::Move => "Move to",
            Place::Again => "Take it again in",
        };
        Some(
            row.child(ui::muted(word, t))
                .children(to.collect::<Vec<_>>()),
        )
    }

    /// "Also taken in", then each other attempt with its result.
    pub(super) fn attempts_line(c: &Course, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let others = courses::attempts(&db(cx), c).unwrap_or_default();
        if others.is_empty() {
            return None;
        }
        let links = others.into_iter().map(|(o, term)| {
            let grade = o
                .grade
                .as_deref()
                .map_or_default(|g| format!(" · {}", final_words(g)));
            let key = ("attempt", u64::try_from(o.id).unwrap_or_default());
            let text = format!("{} · {}{grade}", term.year, term.name);
            ui::text_action(key, text, t)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Nav::Go(Route::Course(o.id)))))
        });
        Some(
            div()
                .flex()
                .flex_none()
                .flex_wrap()
                .items_center()
                .gap(px(14.))
                .child(ui::muted("Also taken in", t))
                .children(links.collect::<Vec<_>>()),
        )
    }

    /// Puts a project away, or brings it back.
    pub(super) fn archive_button(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Div {
        let archived = self.course.as_ref().is_some_and(|c| c.archived);
        let word = if archived { "Bring back" } else { "Archive" };
        div().child(ui::ghost("archive-c", None, word, t).on_click(cx.listener(
            move |this, _, _, cx| {
                if !this.close(cx) {
                    return;
                }
                let r = courses::set_archived(&db(cx), this.id(), !archived);
                if r.is_ok() {
                    cx.emit(Nav::Say(
                        if archived {
                            "Brought back."
                        } else {
                            "Archived. It stays at the end of Projects, and off Today."
                        }
                        .into(),
                    ));
                }
                this.done(r, cx);
            },
        )))
    }
}
