//! The title bar (36 px, like Spectrum's) and the status bar (26 px).

use gpui_kit::component::TitleBar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::{Route, Shell};
use crate::theme::BagelTheme;
use crate::ui::{self, non_drag};

pub const TITLE_BAR_HEIGHT: f32 = 36.;

impl Shell {
    pub(super) fn title_bar(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let set_up = self.route.is_some();
        let palette = non_drag(div().id("palette"))
            .w(px(340.))
            .h(px(26.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.line)
            .bg(t.panel)
            .text_size(px(12.))
            .text_color(t.faint)
            .cursor_pointer()
            .hover(|s| s.border_color(t.line_strong))
            .on_click(cx.listener(|this, _, w, cx| this.open_palette(w, cx)))
            .child(ui::ui_icon("search", 14., t.faint))
            .child("Search or run a command")
            .child(
                div()
                    .ml_auto()
                    .px(px(5.))
                    .border_1()
                    .border_color(t.line)
                    .rounded(px(4.))
                    .text_size(px(11.))
                    .child(if cfg!(target_os = "macos") {
                        "⌘K"
                    } else {
                        "Ctrl K"
                    }),
            );
        let row = div()
            .w(px(0.))
            .flex_grow(1.)
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(10.))
            // room for the window buttons on macOS
            .when(cfg!(target_os = "macos"), |r| r.pl(px(72.)))
            .when(set_up, |r| {
                r.child(
                    non_drag(ui::ghost("home", Some("home"), "Home", t))
                        .on_click(cx.listener(|this, _, w, cx| this.go(Route::Today, w, cx))),
                )
            })
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(t.mute)
                    .truncate()
                    .child(self.crumb(cx)),
            )
            .child(div().flex_grow(1.))
            .when(set_up, |r| r.child(palette))
            .child(div().flex_grow(1.))
            .when(set_up, |r| {
                r.child(
                    non_drag(ui::ghost("sidebar", Some("panel"), "", t)).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.sidebar = !this.sidebar;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().w(px(4.)));
        TitleBar::new()
            .h(px(TITLE_BAR_HEIGHT))
            .bg(t.bg)
            .border_color(t.line)
            .child(row)
    }

    pub(super) fn status_bar(
        &self,
        t: &BagelTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let spectrum = bagel_core::spectrum::data_dir()
            .map(|d| d.join("registry.json"))
            .is_some_and(|f| bagel_core::spectrum::read_registry(&f).is_ok());
        div()
            .h(px(26.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(12.))
            .border_t_1()
            .border_color(t.line)
            .text_size(px(11.5))
            .text_color(t.faint)
            .child(item(
                "lock",
                match crate::root::lock_state(cx) {
                    s if s.encrypted => "Locked on open · encrypted",
                    s if s.on => "Lock on · not encrypted",
                    _ => "Lock off · not encrypted",
                },
                t,
            ))
            .child(item(
                "spectrum",
                if spectrum {
                    "Spectrum connected"
                } else {
                    "Spectrum not found"
                },
                t,
            ))
            .when(!self.status.is_empty(), |s| {
                s.child(
                    div()
                        .text_color(t.mute)
                        .truncate()
                        .child(self.status.clone()),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .child(SharedString::from(format!("{} records", self.records))),
            )
    }
}

fn item(glyph: &str, text: &'static str, t: &BagelTheme) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .gap(px(5.))
        .child(ui::ui_icon(glyph, 13., t.faint))
        .child(text)
}
