//! Shown when the data can't be opened: the reason, and the ways out of it. Not the lock screen,
//! which would ask for a password that can't help.

use std::path::PathBuf;

use bagel_core::Error;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, px,
};

use crate::restore::{Closed, RestoreSheet};
use crate::theme::{BagelTheme, Hue};
use crate::ui::{self, Problem};

pub struct TryAgain;

pub struct OpenError {
    dir: PathBuf,
    problem: Problem,
    original: bool,
    /// The data is from a newer Bagel: only an update helps.
    newer: bool,
    restore: Option<(Entity<RestoreSheet>, Subscription)>,
}

impl EventEmitter<TryAgain> for OpenError {}

impl OpenError {
    pub fn new(dir: PathBuf, e: &Error, _: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&crate::update::updates(cx), |_, _, cx| cx.notify())
            .detach();
        Self {
            dir,
            problem: Problem {
                plain: e.to_string().into(),
                original: e.original().into(),
            },
            original: false,
            newer: e.to_string() == bagel_core::db::NEWER,
            restore: None,
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = cx.new(|cx| RestoreSheet::new(window, cx));
        let sub = cx.subscribe(&sheet, |this, _, _: &Closed, cx| {
            this.restore = None;
            cx.notify();
        });
        self.restore = Some((sheet, sub));
        cx.notify();
    }
}

impl Render for OpenError {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme(cx);
        let me = cx.entity();
        let toggle = move |_: &mut Window, cx: &mut gpui_kit::App| {
            me.update(cx, |this, cx| {
                this.original = !this.original;
                cx.notify();
            });
        };
        let dir = self.dir.clone();
        let update = crate::update::updates(cx);
        let notice = update.read(cx).notice();
        let update = ui::button(
            "open-update",
            Some("sync"),
            notice.as_deref().unwrap_or("Get the new Bagel"),
            &t,
        )
        .on_click(move |_, _, cx| {
            if update.read(cx).release().is_some() {
                update.update(cx, crate::update::Updates::act);
            } else {
                cx.open_url(bagel_core::update::RELEASES);
            }
        });
        let card = div()
            .w(px(460.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::ui_icon("alert", 20., t.hue(Hue::Red).0))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Bagel can't open your data"),
                    ),
            )
            .child(ui::error_box("open-err", &self.problem, self.original, &t, toggle))
            .child(ui::muted(
                if self.newer {
                    "Nothing was changed. Your data is whole and opens again once Bagel is updated."
                } else {
                    "Nothing was changed. A restore keeps the data file you have now, so it can still be repaired later."
                },
                &t,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(
                        ui::button("open-again", None, "Try again", &t)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TryAgain))),
                    )
                    .child(if self.newer {
                        update
                    } else {
                        ui::button("open-restore", Some("sync"), "Restore a backup", &t)
                            .on_click(cx.listener(|this, _, w, cx| this.restore(w, cx)))
                    })
                    .child(
                        ui::ghost("open-folder", Some("folder"), "Show data folder", &t)
                            .on_click(move |_, _, cx| cx.reveal_path(&dir)),
                    ),
            );
        div()
            .size_full()
            .relative()
            .bg(t.bg)
            .text_color(t.text)
            .text_size(px(12.5))
            .font(BagelTheme::ui_font())
            .flex()
            .flex_col()
            .child(crate::menu::title_bar().h(px(36.)).bg(t.bg))
            .child(
                div()
                    .flex_grow(1.)
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(16.))
                    .pb(px(36.))
                    .child(card),
            )
            .children(self.restore.as_ref().map(|(s, _)| s.clone()))
    }
}
