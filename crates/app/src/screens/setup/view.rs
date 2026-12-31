//! Two parts of the setup page: the ways in for someone who has Bagel elsewhere, and where files go.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, FontWeight, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Setup;
use crate::screens::settings;
use crate::shell::{Nav, Route, remember_pane};
use crate::theme::BagelTheme;
use crate::ui;

impl Setup {
    /// For someone who has Bagel elsewhere: nothing below needs answering then.
    pub(super) fn returning(t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let open = |id, icon, label, pane| {
            ui::button(id, Some(icon), label, t).on_click(cx.listener(move |_, _, _, cx| {
                remember_pane(settings::pane(pane), cx);
                cx.emit(Nav::Go(Route::Settings));
            }))
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .py(px(10.))
            .rounded(px(10.))
            .bg(t.subtle)
            .child(
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("I already use Bagel"),
                    )
                    .child(ui::muted("Bring your courses and grades here instead.", t)),
            )
            .child(open(
                "first-restore",
                "folder",
                "Restore a backup",
                "Backup",
            ))
            .child(open("first-join", "sync", "Join my other computer", "Sync"))
    }

    pub(super) fn files_field(&self, t: &BagelTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let me = cx.entity();
        div().flex().flex_col().gap(px(8.)).child(ui::field(
                "Your files",
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(ui::seg("organise", &["Linked where they are", "Organised in a University folder"], usize::from(self.organise), t, move |i, _, cx| me.update(cx, |s, cx| { s.organise = i == 1; cx.notify(); })))
                    .when(self.organise, |d| {
                        d.child(
                            ui::ghost("uni-folder", Some("folder"), "Choose folder", t)
                                .on_click(cx.listener(|_, _, w, cx| Self::choose_folder(w, cx))),
                        )
                        .child(ui::muted(
                            self.folder.as_deref().map_or_else(
                                || "Pick a folder inside OneDrive or another sync drive.".to_owned(),
                                crate::screens::files::short_path,
                            ),
                            t,
                        ))
                    }),
                t,
            ))
            .when(self.organise, |c| {
                c.child(ui::muted(
                    "Bagel makes a folder per term and course (Y1T2 › COMP1080ABC › Lectures, Tutorials, Assignments, Labs). Plain files any computer can open; your grades stay in Bagel, not in this folder. If the folder already has term folders like Y1T1, Bagel offers to import them next.",
                    t,
                ))
            })
    }
}
