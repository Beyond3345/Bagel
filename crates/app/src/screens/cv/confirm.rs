//! Removing something that took work to write asks once, in place. Undo is there only a moment.

use gpui_kit::{
    App, ClickEvent, Div, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use crate::theme::BagelTheme;
use crate::ui;

/// The second click of a double-click. After a removal the list closes up, and that click would
/// land on whatever moved under the pointer.
pub fn second_click(e: &ClickEvent) -> bool {
    e.click_count() > 1
}

/// A quiet `label` button. A click replaces it with `question` and the two answers; "Keep" is at
/// the end, where the button was. `id` must name the thing removed, so the question goes away
/// with it.
#[allow(clippy::too_many_arguments)] // one call per button, each part of the sentence it shows
pub fn ask_first(
    id: impl Into<SharedString>,
    label: &str,
    question: String,
    yes: &str,
    t: &BagelTheme,
    window: &mut Window,
    cx: &mut App,
    on_yes: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let id: SharedString = id.into();
    let asking = window.use_keyed_state(id.clone(), cx, |_, _| false);
    let set = |on: bool| {
        let asking = asking.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            asking.update(cx, |a, cx| {
                *a = on;
                cx.notify();
            });
        }
    };
    let row = div().flex().flex_wrap().items_center().gap(px(6.));
    if !*asking.read(cx) {
        return row.child(ui::ghost(id, None, label, t).on_click(set(true)));
    }
    let row = if question.is_empty() {
        row
    } else {
        row.child(ui::muted(question, t))
    };
    row.child(
        ui::button(SharedString::from(format!("{id}-yes")), None, yes, t).on_click(
            move |e, window, cx| {
                if !second_click(e) {
                    on_yes(e, window, cx);
                }
            },
        ),
    )
    .child(ui::ghost(SharedString::from(format!("{id}-no")), None, "Keep", t).on_click(set(false)))
}
