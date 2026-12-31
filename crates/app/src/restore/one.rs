//! One course out of the chosen backup, put back beside what is in Bagel now.

use bagel_core::backup::{InBackup, Opened};
use gpui_kit::{
    AppContext as _, Context, Div, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{Closed, RestoreSheet, Step};
use crate::screens::count;
use crate::sheet;
use crate::shell::db;
use crate::theme::BagelTheme;
use crate::ui;

pub(super) struct Courses {
    from: Opened,
    list: Vec<InBackup>,
}

impl RestoreSheet {
    /// Opens a copy of the backup and lists its courses.
    pub(super) fn open_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Ready(file, key, _) = &self.step else {
            return;
        };
        if self.task.is_some() {
            return;
        }
        self.error = None;
        let (file, key, dir) = (file.clone(), key.clone(), self.dir.clone());
        let open = cx.background_spawn(async move { Opened::new(&file, &dir, key.as_ref()) });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let r = open.await;
            this.update(cx, |this, cx| {
                this.task = None;
                match r.and_then(|from| Ok((from.courses(&db(cx))?, from))) {
                    Ok((list, from)) => this.step = Step::Courses(Courses { from, list }),
                    Err(e) => this.error = Some(ui::plain(&e)),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn take(&mut self, id: i64, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Step::Courses(c) = &self.step else {
            return;
        };
        match c.from.take(&db(cx), id) {
            Ok(_) => {
                crate::root::say(format!("{name} is back from the backup."), window, cx);
                crate::sync::soon(cx);
                cx.emit(Closed);
            }
            Err(e) => {
                self.error = Some(ui::plain(&e));
                cx.notify();
            }
        }
    }

    pub(super) fn courses(c: &Courses, t: &BagelTheme, cx: &Context<Self>) -> Div {
        let rows = c.list.iter().enumerate().map(|(i, c)| {
            let (id, name) = (c.id, c.name.clone());
            let mut about = vec![count(c.assessments, "assessment")];
            if !c.term.is_empty() {
                about.insert(0, c.term.clone());
            }
            if c.here {
                about.push("in Bagel now: only what is missing comes back".into());
            }
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ui::title_detail(c.name.clone(), about.join(" · "), t))
                .child(ui::ghost(("take-course", i), None, "Put back", t).on_click(
                    cx.listener(move |this, _, window, cx| this.take(id, &name, window, cx)),
                ))
        });
        sheet::body()
            .child(ui::muted(
                "Choose the course to put back with its assessments, marks and links. Nothing else in Bagel changes. Files are not in a backup, so a link opens only if its file is still there.",
                t,
            ))
            .child(
                div()
                    .id("backup-courses")
                    .max_h(px(300.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(rows),
            )
    }
}
