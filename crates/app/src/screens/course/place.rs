//! Where a course or project is kept: another term, or the archive.

use bagel_core::{courses, files};
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::CoursePage;
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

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

    /// "Move to another term", then the terms to choose from.
    pub(super) fn move_row(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let here = self.course.as_ref()?.term_id;
        let terms: Vec<_> = courses::terms(&db(cx))
            .unwrap_or_default()
            .into_iter()
            .filter(|x| Some(x.id) != here)
            .collect();
        if terms.is_empty() {
            return None;
        }
        if !self.moving {
            return Some(div().flex().child(
                ui::ghost("move-c", None, "Move to another term", t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.moving = true;
                        cx.notify();
                    },
                )),
            ));
        }
        let to = terms.into_iter().rev().map(|x| {
            let name = format!("{} · {}", x.year, x.name);
            let key = ("move-to", u64::try_from(x.id).unwrap_or_default());
            ui::ghost(key, None, &name, t)
                .on_click(cx.listener(move |this, _, _, cx| this.move_to(x.id, &name, cx)))
        });
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(ui::muted("Move to", t))
                .children(to.collect::<Vec<_>>()),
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
