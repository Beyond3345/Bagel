//! What every form does: its first field has the keyboard as it opens, Enter in a one-line field
//! saves, Escape closes, and what was typed goes only when the person says so.

use gpui_kit::component::input::{Enter, InputState, TextareaState};
use gpui_kit::{
    App, AppContext as _, ClickEvent, Context, Div, Entity, Global, InteractiveElement,
    KeyDownEvent, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakFocusHandle, Window, div, px,
};

use crate::theme::BagelTheme;
use crate::ui;

type Act<V> = fn(&mut V, &mut Window, &mut Context<V>);

/// A field of several lines. It doesn't bounce at its ends: a bouncing one keeps the whole swipe on
/// a trackpad, and the page under the pointer stops there.
pub fn area(
    hint: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .placeholder(hint)
            .scroll_bounce(false)
    })
}

/// The text field that had the keyboard before the last click, or before a page was asked to go.
#[derive(Default)]
struct Field(Option<WeakFocusHandle>);
impl Global for Field {}

/// Called before a click or a change of page takes the keyboard from a field.
pub fn remember_field(window: &Window, cx: &mut App) {
    let typing = window.context_stack().iter().any(|c| c.contains("Input"));
    if let Some(focus) = window.focused(cx).filter(|_| typing) {
        cx.set_global(Field(Some(focus.downgrade())));
    }
}

/// "Keep editing": typing goes on where it stopped.
fn back_to_field(window: &mut Window, cx: &mut App) {
    let field = cx.default_global::<Field>().0.clone();
    if let Some(focus) = field.and_then(|f| f.upgrade()) {
        window.focus(&focus, cx);
    }
}

/// Enter and Escape for the form drawn in `el`. Enter counts only in a field (a focused button
/// keeps its own), and in a field of several lines only with Cmd or Ctrl.
pub fn keys<V: 'static, E: InteractiveElement>(
    el: E,
    save: Act<V>,
    escape: Act<V>,
    cx: &Context<V>,
) -> E {
    let el = el.on_action(cx.listener(move |v, _: &Enter, window, cx| save(v, window, cx)));
    on_escape(el, escape, cx)
}

/// Escape alone, for what has nothing to save.
pub fn on_escape<V: 'static, E: InteractiveElement>(el: E, escape: Act<V>, cx: &Context<V>) -> E {
    el.on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
        if e.keystroke.key == "escape" {
            cx.stop_propagation();
            escape(v, window, cx);
        }
    }))
}

pub fn values(inputs: &[Entity<InputState>], cx: &gpui_kit::App) -> Vec<String> {
    let value = |i: &Entity<InputState>| i.read(cx).value().to_string();
    inputs.iter().map(value).collect()
}

/// What a form saves, field by field: what was typed where `now` differs from `was`, as the form
/// opened; else `fresh`, what is saved by now, which another computer may have changed meanwhile.
pub fn over(was: &[String], now: &[String], fresh: Vec<String>) -> Vec<String> {
    let typed = was.iter().zip(now);
    fresh
        .into_iter()
        .zip(typed)
        .map(|(fresh, (was, now))| bagel_core::pick(fresh, was, now))
        .collect()
}

/// What an open form held when it opened, and whether it is asking about what changed since.
#[derive(Default)]
pub struct Unsaved {
    was: Vec<String>,
    asking: bool,
}

impl Unsaved {
    pub fn opened(was: Vec<String>) -> Self {
        Self { was, asking: false }
    }

    /// See `over`.
    pub fn over(&self, now: &[String], fresh: Vec<String>) -> Vec<String> {
        over(&self.was, now, fresh)
    }

    pub fn changed(&self, now: &[String]) -> bool {
        self.was != now
    }

    /// Whether the form, holding `now`, can close with nothing lost. If not, it asks.
    pub fn may_close(&mut self, now: &[String]) -> bool {
        self.may_close_if(!self.changed(now))
    }

    /// The same for a form that knows by itself whether it is `unchanged`.
    pub fn may_close_if(&mut self, unchanged: bool) -> bool {
        self.asking = !unchanged;
        unchanged
    }

    pub fn keep(&mut self) {
        self.asking = false;
    }

    /// `page` with the question above it, outside what scrolls, so it is seen from anywhere in it.
    pub fn above<V: 'static>(
        &self,
        page: impl gpui_kit::IntoElement,
        t: &BagelTheme,
        discard: Act<V>,
        keep: Act<V>,
        cx: &Context<V>,
    ) -> Div {
        let asked = self.question(t, discard, keep, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(asked.map(|q| div().flex_none().px(px(20.)).pt(px(12.)).child(q)))
            .child(div().relative().flex_1().min_h_0().child(page))
    }

    /// The question, while it is asked. `discard` closes the form.
    pub fn question<V: 'static>(
        &self,
        t: &BagelTheme,
        discard: Act<V>,
        keep: Act<V>,
        cx: &Context<V>,
    ) -> Option<Div> {
        let click = |act: Act<V>| {
            cx.listener(move |v, _: &ClickEvent, window, cx| {
                act(v, window, cx);
                cx.notify();
            })
        };
        self.asking.then(|| {
            div()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(t.hue(crate::theme::Hue::Red).0)
                        .child("What you typed here isn't saved."),
                )
                .child(
                    ui::button("unsaved-keep", None, "Keep editing", t).on_click(cx.listener(
                        move |v, _: &ClickEvent, window, cx| {
                            keep(v, window, cx);
                            back_to_field(window, cx);
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ui::ghost("unsaved-drop", None, "Discard changes", t).on_click(click(discard)),
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Unsaved;

    #[test]
    fn a_form_saves_only_what_was_typed() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        let saved = super::over(&v("AA100 3 80"), &v("AA101 3 80"), v("AA100 4 90"));
        assert_eq!(saved, v("AA101 4 90"));
    }

    #[test]
    fn a_form_asks_only_about_what_changed() {
        let v = |s: &str| vec![s.to_owned(), "3".to_owned()];
        let mut form = Unsaved::opened(v("Statics"));
        assert!(form.may_close(&v("Statics")) && !form.asking);
        assert!(!form.may_close(&v("Statics 2")) && form.asking);
        // typed back to what it was: nothing to lose, so no question either
        assert!(form.may_close(&v("Statics")) && !form.asking);
    }
}
