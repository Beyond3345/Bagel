//! A double-click does one thing. When the first click has written data, or put another page, sheet
//! or palette under the pointer, the second press goes nowhere: it would land on whatever moved
//! there. A button that is meant to be pressed twice (`Move up`) says so with `item`.

use std::rc::Rc;

use gpui_kit::{
    AnyView, App, ClickEvent, Global, IntoElement, MouseDownEvent, MouseUpEvent, Styled as _,
    canvas,
};

use crate::shell::db;
use crate::ui::OpenSheet;

/// What is under the pointer: the data's count of changes, the page, a sheet, the palette.
type Seen = (u64, gpui_kit::EntityId, bool, bool);

#[derive(Default)]
struct Clicks {
    /// As the last single click ended, before anything answered it.
    before: Option<Seen>,
    /// What a click moved; the next click of the same run moves it again.
    item: Option<i64>,
}
impl Global for Clicks {}

fn seen(page: &AnyView, palette: bool, cx: &mut App) -> Seen {
    let sheet = cx.default_global::<OpenSheet>().0.is_some();
    (db(cx).total_changes(), page.entity_id(), sheet, palette)
}

/// Listens before every button, sheets and the palette included: a div's own listeners hear
/// nothing of a press on what is drawn over it. `here` gives the page and whether the palette is
/// open. Drawn first in the window.
pub fn watch(here: impl Fn(&App) -> Option<(AnyView, bool)> + 'static) -> impl IntoElement {
    let here = Rc::new(here);
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let at = here.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.capture() {
                    crate::form::remember_field(window, cx);
                }
                if phase.capture()
                    && e.click_count > 1
                    && let Some((page, palette)) = at(cx)
                    && spent(&page, palette, cx)
                {
                    cx.stop_propagation();
                }
            });
            let at = here.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                if phase.capture()
                    && e.click_count < 2
                    && let Some((page, palette)) = at(cx)
                {
                    let before = Some(seen(&page, palette, cx));
                    *cx.default_global() = Clicks { before, item: None };
                }
            });
        },
    )
    .absolute()
    .size_0()
}

/// Whether the first click of this double-click changed what is there.
fn spent(page: &AnyView, palette: bool, cx: &mut App) -> bool {
    let now = seen(page, palette, cx);
    let last = cx.default_global::<Clicks>();
    last.item.is_none() && last.before.is_some_and(|b| b != now)
}

/// The item a click on `id`'s "Move up" is about. After the first click another one stands under
/// the pointer, and the next clicks still mean the first.
pub fn item(id: i64, e: &ClickEvent, cx: &mut App) -> i64 {
    let last = cx.default_global::<Clicks>();
    if e.click_count() < 2 {
        last.item = Some(id);
    }
    last.item.unwrap_or(id)
}
