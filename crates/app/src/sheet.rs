//! The card over a dimmed page that Settings' sheets, the restore and Root's messages share.

use gpui_kit::base::FocusTrapElement as _;
use gpui_kit::{
    App, Div, FocusHandle, FontWeight, InteractiveElement as _, KeyDownEvent, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, hsla, px,
};

use crate::theme::{BagelTheme, Hue};
use crate::ui::OpenSheet;

/// `foot` holds the buttons and any error; it stays in view while the body scrolls. `focus` keeps the keyboard in the sheet, Tab included, so Escape reaches it and nothing reaches
/// the page.
pub fn sheet(
    title: &str,
    body: Div,
    foot: Div,
    focus: &FocusHandle,
    on_escape: Option<impl Fn(&mut Window, &mut App) + 'static>,
    t: &BagelTheme,
    cx: &mut App,
) -> Stateful<Div> {
    // the keyboard comes back here when a button that had it goes away
    cx.set_global(OpenSheet(Some(focus.clone())));
    let card = div()
        .occlude()
        .w(px(460.))
        .max_w_full()
        .max_h_full()
        .flex()
        .flex_col()
        .bg(t.panel)
        .border_1()
        .border_color(t.line)
        .rounded(px(12.))
        .overflow_hidden()
        .child(
            div()
                .h(px(36.))
                .flex_none()
                .px(px(14.))
                .flex()
                .items_center()
                .border_b_1()
                .border_color(t.line)
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(title.to_owned())),
        )
        .child(
            div()
                .id("sheet-body")
                .min_h_0()
                .overflow_y_scroll()
                .child(div().px(px(16.)).py(px(14.)).child(body)),
        )
        .child(
            foot.flex_none()
                .px(px(16.))
                .py(px(10.))
                .border_t_1()
                .border_color(t.line),
        );
    div()
        .id("sheet-scrim")
        .occlude()
        .capture_key_down(move |e: &KeyDownEvent, window, cx| {
            if e.keystroke.key == "escape"
                && let Some(close) = &on_escape
            {
                cx.stop_propagation();
                close(window, cx);
            }
        })
        .absolute()
        .inset_0()
        .bg(hsla(0., 0., 0., 0.18))
        .text_color(t.text)
        .text_size(px(12.5))
        .font(BagelTheme::ui_font())
        .flex()
        .items_start()
        .justify_center()
        .py(px(48.))
        .px(px(16.))
        .child(card.focus_trap("sheet-card", focus))
}

/// A sheet's content, top to bottom.
pub fn body() -> Div {
    div().flex().flex_col().gap(px(10.))
}

/// A sheet's end: what went wrong, and the buttons.
pub fn foot(problem: Option<Div>, buttons: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .children(problem)
        .child(buttons)
}

/// The buttons at a sheet's end.
pub fn buttons() -> Div {
    div().flex().flex_wrap().justify_end().gap(px(8.))
}

pub fn error(text: impl Into<SharedString>, t: &BagelTheme) -> Div {
    div()
        .min_w_0()
        .text_size(px(12.))
        .text_color(t.hue(Hue::Red).0)
        .child(text.into())
}
