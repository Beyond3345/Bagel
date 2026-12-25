//! Moving a record to another section, and removing one.

use bagel_core::cv;
use gpui_kit::{
    Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{CvPage, count, uid};
use crate::shell::{CvAt, db};
use crate::theme::BagelTheme;
use crate::ui;

impl CvPage {
    /// After a removal: the record it stood under, else its section, never another record chosen
    /// for you.
    pub(super) fn remove_record(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.record.as_ref().filter(|s| s.entry.id == id) else {
            return;
        };
        let next = s
            .entry
            .parent_id
            .map_or(CvAt::Section(s.section.id), CvAt::Record);
        let r =
            crate::undo::record("Record removed", cx, |c| cv::remove_entry(c, id)).map(|()| next);
        self.done(r, window, cx);
    }

    /// "Remove this record with 2 earlier roles and 1 file?"
    pub(super) fn removal_question(&self) -> String {
        let (roles, files) = self
            .record
            .as_ref()
            .map_or((0, 0), |s| (s.roles.len(), s.files.len()));
        let with: Vec<String> = [(roles, "earlier role"), (files, "file")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, one)| count(n, one))
            .collect();
        if with.is_empty() {
            "Remove this record?".into()
        } else {
            format!("Remove this record with {}?", with.join(" and "))
        }
    }

    /// The other sections of records, to move this one to.
    pub(super) fn move_menu(
        &self,
        id: i64,
        from: i64,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> Div {
        let others = self
            .sections
            .iter()
            .filter(|s| s.kind == "entries" && s.id != from)
            .map(|s| {
                let to = s.id;
                ui::button(("move-to", uid(to)), None, &s.title, t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.moving = false;
                        let r = cv::move_entry(&db(cx), id, to);
                        if r.is_ok() {
                            this.open.insert(to);
                        }
                        this.keep(r, cx);
                    },
                ))
            })
            .collect::<Vec<_>>();
        let none = others.is_empty();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(ui::muted(
                if none {
                    "There is no other section of records yet. Choose Add, then a new section."
                } else {
                    "Move to"
                },
                t,
            ))
            .children(others)
    }
}
