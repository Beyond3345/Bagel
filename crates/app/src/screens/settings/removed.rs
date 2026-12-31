//! Settings › Backup › Recently removed: what was removed on this computer in the last 30 days.

use bagel_core::undo;
use gpui_kit::{
    Context, InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, px,
};

use super::{Opt, SettingsPage, opt};
use crate::shell::{Nav, db};
use crate::theme::BagelTheme;
use crate::ui;

impl SettingsPage {
    pub(super) fn recently_removed(t: &BagelTheme, cx: &Context<Self>) -> Option<Opt> {
        let title = "Recently removed";
        let list = match undo::kept(&db(cx)) {
            Ok(list) if list.is_empty() => return None,
            Ok(list) => list,
            Err(e) => return Some(opt(title, format!("This can't be read. {e}"), div())),
        };
        let rows = list.into_iter().enumerate().map(|(i, k)| {
            let id = k.id;
            let (name, what) = if k.name.is_empty() {
                (k.what, String::new())
            } else {
                (k.name, format!("{} · ", k.what))
            };
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(ui::title_detail(
                    name,
                    format!("{what}{}", k.at.replace('T', " ")),
                    t,
                )))
                .child(
                    ui::ghost(("put-back", i), None, "Put back", t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let r = undo::put_back(&db(cx), id);
                            // the offer in the status bar may be this same one
                            crate::undo::forget(cx);
                            let said = match &r {
                                Ok(note) => note.clone().unwrap_or_else(|| "Put back.".into()),
                                Err(_) => String::new(),
                            };
                            this.done(r.map(drop), cx);
                            if !said.is_empty() {
                                cx.emit(Nav::Say(said.into()));
                            }
                        },
                    )),
                )
        });
        Some(Opt {
            stack: true,
            ..opt(
                title,
                "What you removed on this computer in the last 30 days. Put back brings one back with all that went with it, and its files from the Trash if they are still there.",
                div()
                    .id("recently-removed")
                    .w_full()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .children(rows),
            )
        })
    }
}
