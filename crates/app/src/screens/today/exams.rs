//! The exams ahead in one list: when each is, and the first line of its notes for the room, the
//! seat or what to bring.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, Div, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

use super::{Today, days_left};
use crate::screens::due_text;
use crate::shell::{Nav, Route};
use crate::theme::BagelTheme;
use crate::ui;

impl Today {
    /// `None` when there is none to list.
    pub(super) fn exams(&self, t: &BagelTheme, cx: &mut Context<Self>) -> Option<Div> {
        let n = self.exams.len();
        let rows = self.exams.iter().enumerate().map(|(i, (a, note))| {
            let (code, icon, hue) = self.identity(a.course_id);
            let (id, due) = (a.id, a.due_at().unwrap_or(self.now));
            let title = format!("{code} {}", a.title);
            let detail = if note.is_empty() {
                "Put the room and seat in its notes".to_owned()
            } else {
                note.clone()
            };
            ui::row(t, i + 1 == n)
                .id(("exam", u64::try_from(id).unwrap_or_default()))
                .map(|r| ui::press(r, title.clone(), t))
                .cursor_pointer()
                .hover(|r| r.bg(t.subtle))
                .child(ui::badge(&icon, hue, 24., t))
                .child(ui::title_detail(title, detail, t))
                .child(ui::tag(days_left(due, self.now), None, t))
                .child(
                    div()
                        .flex_none()
                        .text_size(px(11.5))
                        .text_color(t.mute)
                        .child(due_text(due)),
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(Nav::Go(Route::Assessment(id)));
                }))
        });
        (n > 0).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(ui::label(format!("Exams ahead · {n}"), t))
                .child(ui::panel(t).children(rows))
        })
    }
}
